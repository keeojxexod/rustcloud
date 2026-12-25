<script>
  import { onMount, tick, untrack } from 'svelte';
  import {
    ChevronRight,
    ChevronDown,
    Plus,
    List,
    LayoutGrid,
    Info,
    MoreVertical,
    Copy,
    Check,
    CheckSquare,
    Square,
    Trash2,
    RotateCcw,
    Activity,
    Download,
    FolderInput,
    ClipboardPaste,
    ClipboardList,
    Share2,
    X,
    FolderOpen,
    FolderPlus,
    Upload,
    ArrowUp,
    ArrowDown,
    WifiOff,
    Tag,
    Clock,
    Star,
    Users,
    Folder,
    Image as ImageIcon,
    AudioLines,
    Video,
    Archive,
    FileText,
    Search,
  } from 'lucide-svelte';
  import './lib/skins.css';
  import {
    verifyLogin,
    listFiles,
    listFavorites,
    createFolder,
    uploadFile,
    deleteItem,
    moveItem,
    moveItems,
    toggleFavorite,
    searchFiles,
    searchFilesPage,
    listShares,
    listSharedWithMe,
    searchSharees,
    createPublicShare,
    deleteShare,
    fetchActivity,
    fetchPreviewBlob,
    listTrash,
    restoreTrashItem,
    deleteTrashItem,
    emptyTrash,
    fetchRecentFiles,
    downloadZip,
    fetchServerTags,
    addServerTag,
    removeServerTag,
    formatDate,
    listFileVersions,
    deleteFileVersion as deleteVersionRequest,
    restoreFileVersion as restoreVersionRequest,
    downloadFileVersion as downloadVersionRequest,
  } from './lib/api.js';
  import { sortItems } from './lib/sort.js';
  import { FILE_TYPE_FILTERS, fileTypeMatches, fileTypeMime } from './lib/fileTypes.js';
  import Login from './components/Login.svelte';
  import Topbar from './components/Topbar.svelte';
  import Breadcrumbs from './components/Breadcrumbs.svelte';
  import SidebarHeader from './components/SidebarHeader.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import FileList from './components/FileList.svelte';
  import FileGrid from './components/FileGrid.svelte';
  import Inspector from './components/Inspector.svelte';
  import SearchDialog from './components/SearchDialog.svelte';
  import Lightbox from './components/Lightbox.svelte';
  import Tooltip from './components/Tooltip.svelte';
  import AutoScrollbar from './components/AutoScrollbar.svelte';
  import Toasts from './components/Toasts.svelte';
  import ContextMenu from './components/ContextMenu.svelte';
  import FileTypeIcon from './components/FileTypeIcon.svelte';
  import MenuPopup from './components/MenuPopup.svelte';
  import SettingsModal from './components/SettingsModal.svelte';
  import ShareModal from './components/ShareModal.svelte';
  import SelectionPill from './components/SelectionPill.svelte';
  import BottomStatusPill from './components/BottomStatusPill.svelte';
  import DetailsModal from './components/DetailsModal.svelte';
  import ConfirmDialog from './components/ConfirmDialog.svelte';
  import TrashInspector from './components/TrashInspector.svelte';

  const FILE_TYPE_ICONS = {
    all: LayoutGrid,
    folders: Folder,
    images: ImageIcon,
    audio: AudioLines,
    video: Video,
    archives: Archive,
    docs: FileText,
  };

  const accentIds = new Set([
    'cobalt', 'sky', 'teal', 'emerald', 'indigo', 'violet',
    'orchid', 'rose', 'coral', 'amber', 'slate',
  ]);
  const legacyAccentAliases = {
    bronze: 'coral', honey: 'amber', terracotta: 'coral', plum: 'violet',
    blue: 'cobalt', cyan: 'sky', olive: 'emerald', graphite: 'slate',
  };
  const storedAccent = localStorage.getItem('rc_accent');

  let skin = $state(localStorage.getItem('rc_skin') || 'modern');
  let theme = $state(localStorage.getItem('rc_theme') || 'light');
  let accent = $state(
    legacyAccentAliases[storedAccent] || (accentIds.has(storedAccent) ? storedAccent : 'cobalt'),
  );
  let alwaysShowChecks = $state(localStorage.getItem('rc_always_checks') === '1');
  let wsOffline = $state(false);
  let isScrolling = $state(false);
  let scrollHideTimer;
  function onListScroll() {
    isScrolling = true;
    clearTimeout(scrollHideTimer);
    scrollHideTimer = setTimeout(() => { isScrolling = false; }, 900);
    if (marqueeSession?.active) queueMarqueeSelectionUpdate();
    loadSearchMoreIfNeeded();
  }

  // Rubber-band (marquee) selection box. The session keeps content coordinates
  // so virtualized rows can be selected again as the list auto-scrolls.
  const MARQUEE_DRAG_THRESHOLD = 6;
  const MARQUEE_SCROLL_EDGE = 36;
  let marquee = $state(null); // { active, rect } — rect is in viewport coordinates
  let marqueeSession = null;
  let marqueeAutoScrollFrame = 0;
  let marqueeUpdateFrame = 0;

  function clampMarquee(value, min, max) {
    return Math.min(max, Math.max(min, value));
  }

  function pointInMarqueeList(x, y, rect) {
    return !!rect && x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
  }

  function marqueeGeometry(session, listRect) {
    const scroller = scrollContainerEl;
    const scrollTop = scroller?.scrollTop || 0;
    const anchorX = session.anchorX ?? session.pointerX;
    const pointerContentY = session.pointerY - listRect.top + scrollTop;
    const content = {
      left: clampMarquee(Math.min(anchorX, session.pointerX), listRect.left, listRect.right),
      right: clampMarquee(Math.max(anchorX, session.pointerX), listRect.left, listRect.right),
      top: Math.min(session.anchorContentY, pointerContentY),
      bottom: Math.max(session.anchorContentY, pointerContentY),
    };
    const toViewportY = (y) => y + listRect.top - scrollTop;
    const rect = {
      left: content.left,
      right: content.right,
      top: clampMarquee(toViewportY(content.top), listRect.top, listRect.bottom),
      bottom: clampMarquee(toViewportY(content.bottom), listRect.top, listRect.bottom),
    };
    return { content, rect };
  }

  function syncMarqueeVisual() {
    const session = marqueeSession;
    const listRect = scrollContainerEl?.getBoundingClientRect();
    if (!session || !listRect) {
      marquee = null;
      return;
    }
    // Once the rectangle has been drawn, keep it visible outside the list.
    // marqueeGeometry clamps the visible rectangle to the list bounds.
    const active = session.active && session.initialized;
    const geometry = active ? marqueeGeometry(session, listRect) : null;
    session.contentRect = geometry?.content || null;
    session.rect = geometry?.rect || null;
    marquee = geometry ? { active: true, rect: geometry.rect } : null;
  }

  function onMarqueeDown(e) {
    if (e.pointerType !== 'mouse' || e.button !== 0 || section === 'activity') return;
    const t = e.target;
    if (!(t instanceof Element)) return;
    // Controls and file rows keep their normal click/drag behavior. Empty
    // areas everywhere else can start a selection, including the side panels.
    if (t.closest('input, button, a, select, textarea, [role="button"], [role="link"], [contenteditable="true"], [data-path], .buffer-menu-wrap, .new-btn-wrap, .sort-menu-wrap, .filter-menu-wrap, .avatar-wrap')) return;
    if (searchOpen || settingsOpen || shareModalOpen || detailsModalOpen || trashConfirm || versionDeleteTarget || contextMenu.item || selMenuOpen || previewIndex >= 0 || (section === 'tags' && !selectedTag)) return;
    bufferMenuOpen = false;
    newMenuOpen = false;
    sortMenuOpen = false;
    filterMenuOpen = false;
    userMenuOpen = false;
    const listRect = scrollContainerEl?.getBoundingClientRect();
    const inside = pointInMarqueeList(e.clientX, e.clientY, listRect);
    marqueeSession = {
      startX: e.clientX,
      startY: e.clientY,
      pointerX: e.clientX,
      pointerY: e.clientY,
      anchorX: inside ? e.clientX : null,
      anchorContentY: inside && listRect ? e.clientY - listRect.top + (scrollContainerEl?.scrollTop || 0) : null,
      active: false,
      inside,
      initialized: false,
      geometry: new Map(),
      contentRect: null,
      rect: null,
      autoScroll: 0,
    };
    marquee = null;
    window.addEventListener('pointermove', onMarqueeMove);
    window.addEventListener('pointerup', onMarqueeUp);
    window.addEventListener('pointercancel', onMarqueeUp);
  }

  function onMarqueeMove(e) {
    const session = marqueeSession;
    const listRect = scrollContainerEl?.getBoundingClientRect();
    if (!session || !listRect) return;
    session.pointerX = e.clientX;
    session.pointerY = e.clientY;
    session.inside = pointInMarqueeList(e.clientX, e.clientY, listRect);
    if (!session.active && (
      Math.abs(e.clientX - session.startX) > MARQUEE_DRAG_THRESHOLD
      || Math.abs(e.clientY - session.startY) > MARQUEE_DRAG_THRESHOLD
    )) session.active = true;
    // If the drag started outside the list, selection begins at the point
    // where the pointer enters the list rather than at the outside anchor.
    if (session.inside && session.anchorX == null) {
      session.anchorX = e.clientX;
      session.anchorContentY = e.clientY - listRect.top + (scrollContainerEl?.scrollTop || 0);
    }
    if (session.active && session.anchorX != null && !session.initialized) {
      session.initialized = true;
      session.geometry.clear();
      checkedPaths = new Set();
    }
    syncMarqueeVisual();
    if (!session.active || !session.contentRect) {
      stopMarqueeAutoScroll();
      return;
    }
    updateMarqueeSelection(session.contentRect);
    updateMarqueeAutoScroll();
  }

  function onMarqueeUp() {
    window.removeEventListener('pointermove', onMarqueeMove);
    window.removeEventListener('pointerup', onMarqueeUp);
    window.removeEventListener('pointercancel', onMarqueeUp);
    stopMarqueeAutoScroll();
    if (marqueeUpdateFrame) cancelAnimationFrame(marqueeUpdateFrame);
    marqueeUpdateFrame = 0;
    marqueeSession = null;
    marquee = null;
  }

  function sameMarqueePaths(left, right) {
    if (left.size !== right.size) return false;
    for (const path of left) if (!right.has(path)) return false;
    return true;
  }

  function updateMarqueeSelection(contentRect) {
    const session = marqueeSession;
    const scroller = scrollContainerEl;
    if (!session?.active || !contentRect || !scroller) return;
    const scrollerRect = scroller.getBoundingClientRect();
    const scrollTop = scroller.scrollTop;
    const currentPaths = displayedPathSet;
    const next = new Set();
    const intersects = (geometry) => (
      geometry.right >= contentRect.left
      && geometry.left <= contentRect.right
      && geometry.bottom >= contentRect.top
      && geometry.top <= contentRect.bottom
    );

    // Keep geometry for selected rows that virtualization has unmounted. This
    // lets scrolling extend the selection without losing earlier rows, and
    // still allows moving the rectangle back to deselect them.
    for (const [path, geometry] of session.geometry) {
      if (!currentPaths.has(path)) session.geometry.delete(path);
      else if (intersects(geometry)) next.add(path);
      else session.geometry.delete(path);
    }

    const elements = scroller.querySelectorAll('[data-path]');
    for (const el of elements) {
      const path = el.getAttribute('data-path');
      if (!path || !currentPaths.has(path)) continue;
      const bounds = el.getBoundingClientRect();
      const geometry = {
        left: bounds.left,
        right: bounds.right,
        top: bounds.top - scrollerRect.top + scrollTop,
        bottom: bounds.bottom - scrollerRect.top + scrollTop,
      };
      if (intersects(geometry)) {
        next.add(path);
        session.geometry.set(path, geometry);
      } else if (session.geometry.has(path)) {
        session.geometry.delete(path);
        next.delete(path);
      }
    }
    if (!sameMarqueePaths(next, checkedPaths)) checkedPaths = next;
  }

  function queueMarqueeSelectionUpdate() {
    if (marqueeUpdateFrame) return;
    marqueeUpdateFrame = requestAnimationFrame(() => {
      marqueeUpdateFrame = 0;
      const session = marqueeSession;
      if (!session?.active) return;
      tick().then(() => {
        if (marqueeSession !== session || !session.active) return;
        syncMarqueeVisual();
        if (session.contentRect) updateMarqueeSelection(session.contentRect);
      });
    });
  }

  function stopMarqueeAutoScroll() {
    if (marqueeAutoScrollFrame) cancelAnimationFrame(marqueeAutoScrollFrame);
    marqueeAutoScrollFrame = 0;
    if (marqueeSession) marqueeSession.autoScroll = 0;
  }

  function updateMarqueeAutoScroll() {
    const session = marqueeSession;
    const scroller = scrollContainerEl;
    if (!session?.active || !scroller) {
      stopMarqueeAutoScroll();
      return;
    }
    const rect = scroller.getBoundingClientRect();
    let direction = 0;
    if (session.pointerY >= rect.bottom - MARQUEE_SCROLL_EDGE) direction = 1;
    else if (session.pointerY <= rect.top + MARQUEE_SCROLL_EDGE) direction = -1;
    session.autoScroll = direction;
    if (!direction) {
      stopMarqueeAutoScroll();
      return;
    }
    if (marqueeAutoScrollFrame) return;

    const step = () => {
      marqueeAutoScrollFrame = 0;
      const currentSession = marqueeSession;
      const currentScroller = scrollContainerEl;
      if (!currentSession?.active || !currentSession.autoScroll || !currentScroller) return;
      const currentRect = currentScroller.getBoundingClientRect();
      const distance = currentSession.autoScroll > 0
        ? currentRect.bottom - currentSession.pointerY
        : currentSession.pointerY - currentRect.top;
      const intensity = clampMarquee(1 - distance / MARQUEE_SCROLL_EDGE, 0, 1);
      const speed = 3 + intensity * 15;
      const maxScroll = Math.max(0, currentScroller.scrollHeight - currentScroller.clientHeight);
      const next = clampMarquee(
        currentScroller.scrollTop + currentSession.autoScroll * speed,
        0,
        maxScroll,
      );
      if (next === currentScroller.scrollTop) {
        currentSession.autoScroll = 0;
        return;
      }
      currentScroller.scrollTop = next;
      queueMarqueeSelectionUpdate();
      marqueeAutoScrollFrame = requestAnimationFrame(step);
    };
    marqueeAutoScrollFrame = requestAnimationFrame(step);
  }
  let user = $state(localStorage.getItem('rc_user') || '');
  let auth = $state(localStorage.getItem('rc_auth') || '');

  let loginError = $state('');
  let loginLoading = $state(false);

  let currentPath = $state('');
  let dropTargetLabel = $derived(currentPath ? `/${currentPath}` : 'All files (/)');
  let routeReady = $state(false);
  let routeSequence = 0;
  let section = $state('files'); // 'files' | 'recent' | 'favorites' | 'tags' | 'shares' | 'activity' | 'search'
  let typeFilter = $state('all'); // all | folders | images | audio | video | archives | docs
  const storedViewMode = localStorage.getItem('rc_view_mode');
  let viewMode = $state(storedViewMode === 'grid' ? 'grid' : 'list'); // 'list' | 'grid'
  let sidebarExpanded = $state(true);
  let inspectorOpen = $state(false);
  let selMenuOpen = $state(false);
  let selMenuPointer = $state(null);
  let selMenuFromPanel = $state(true);
  let mobileMenuOpen = $state(false);
  let searchOpen = $state(false);

  let items = $state([]);
  let recentFiles = $state([]);
  let recentLoading = $state(true);
  let recentRequest = 0;
  let recentRequestActive = false;
  let recentLoaded = false;
  let recentOwner = '';
  let recentClientUpdated = false;
  let trashItems = $state([]);
  let quotaUsed = $state(0);
  let quotaAvailable = $state(0);
  let allShares = $state([]);
  let sharedWithMeList = $state([]);
  let activityList = $state([]);
  let itemActivity = $state([]);
  let loading = $state(false);
  let showLoadingIndicator = $state(false);
  let loadingIndicatorTimer;
  let directoryLoadSequence = 0;
  let busy = $state(false);
  let isBusy = $derived(loading || busy);

  $effect(() => {
    clearTimeout(loadingIndicatorTimer);
    showLoadingIndicator = false;
    if (!loading) return;
    loadingIndicatorTimer = setTimeout(() => {
      if (loading) showLoadingIndicator = true;
    }, 1000);
    return () => clearTimeout(loadingIndicatorTimer);
  });
  let creatingFolder = $state(false);
  let errorMsg = $state('');

  let searchQuery = $state('');
  let searchResults = $state([]);
  let searchListItems = $state([]);
  let searchListCursor = $state(0);
  let searchListTotal = $state(null);
  let searchListFileTotal = $state(null);
  let searchListHasMore = $state(false);
  let searchListLoadingMore = $state(false);
  let searchListLoading = $state(false);
  let searchListError = $state('');
  let searchListSequence = 0;
  let searchListQuery = '';
  let searchListSort = 'name';
  let searchListDirection = 'asc';
  let searchListMime = '';
  let searchListRequestKey = '';
  const SEARCH_PAGE_SIZE = 100;
  let searching = $state(false);
  let newMenuOpen = $state(false);
  let bufferMenuOpen = $state(false);
  let userMenuOpen = $state(false);
  let settingsOpen = $state(false);
  let avatarVersion = $state(0);
  const publicShareMatch = window.location.pathname.match(/^\/s\/([^/]+)\/?/);
  const publicShareToken = publicShareMatch ? decodeURIComponent(publicShareMatch[1]) : '';
  let publicShareInfo = $state(null);
  let canEditCurrent = $derived(!publicShareToken || Boolean(publicShareInfo?.canEdit));
  let currentIncomingShare = $derived.by(() => {
    if (publicShareToken || section !== 'files' || !currentPath) return null;
    const topSeg = currentPath.replace(/^\/+|\/+$/g, '').split('/')[0];
    return sharedWithMeList.find((s) => (s.file_target || s.path || '').replace(/^\/+|\/+$/g, '') === topSeg) || null;
  });
  let isReadOnlyIncomingShare = $derived(
    Boolean(currentIncomingShare && (Number(currentIncomingShare.permissions) & (2 | 4 | 8)) === 0)
  );
  let shareModalOpen = $state(false);
  let shareModalItem = $state(null);
  let detailsModalOpen = $state(false);
  let detailsModalItem = $state(null);
  let sortMenuOpen = $state(false);
  let filterMenuOpen = $state(false);

  const storedSortBy = localStorage.getItem('rc_sort_by');
  const storedSortDir = localStorage.getItem('rc_sort_dir');
  let sortBy = $state(['name', 'date', 'size', 'originalPath'].includes(storedSortBy) ? storedSortBy : 'name');
  let sortDir = $state(storedSortDir === 'desc' || storedSortDir === 'asc' ? storedSortDir : 'asc');

  $effect(() => {
    localStorage.setItem('rc_view_mode', viewMode);
  });

  $effect(() => {
    localStorage.setItem('rc_sort_by', sortBy);
    localStorage.setItem('rc_sort_dir', sortDir);
  });
  localStorage.removeItem('rc_tags');
  let tagsMap = $state({});
  let selectedTag = $state('');
  let focusedTag = $state('');
  let tagSortBy = $state('name'); // 'name' | 'count'
  let tagSortDir = $state('asc'); // 'asc' | 'desc'
  function toggleTagSort(col) {
    if (tagSortBy === col) {
      tagSortDir = tagSortDir === 'asc' ? 'desc' : 'asc';
    } else {
      tagSortBy = col;
      tagSortDir = col === 'count' ? 'desc' : 'asc';
    }
  }
  let tagFolders = $derived.by(() => {
    const counts = new Map();
    for (const tags of Object.values(tagsMap)) {
      for (const t of tags || []) {
        counts.set(t, (counts.get(t) || 0) + 1);
      }
    }
    const dir = tagSortDir === 'asc' ? 1 : -1;
    return [...counts.entries()]
      .map(([tag, count]) => ({ tag, count }))
      .sort((a, b) => {
        if (tagSortBy === 'count') {
          return (a.count - b.count) * dir || a.tag.localeCompare(b.tag);
        }
        return a.tag.localeCompare(b.tag) * dir;
      });
  });
  let checkedPaths = $state(new Set());
  let lastCheckedPath = $state('');
  let selectionAnchorIndex = $state(-1);
  let shiftHeld = $state(false);
  let ctrlHeld = $state(false);
  let renamingPath = $state('');
  let scrollContainerEl = $state(null);
  let mainEl = $state(null);

  // Virtual clipboard for Move / Paste
  function loadStoredClipboard() {
    try {
      const raw = localStorage.getItem('rc_clipboard_items');
      const parsed = raw ? JSON.parse(raw) : [];
      return Array.isArray(parsed) ? parsed.filter((x) => x && typeof x.path === 'string') : [];
    } catch {
      return [];
    }
  }
  const initialClipboard = loadStoredClipboard();
  let clipboardItems = $state(initialClipboard);
  let clipboardPaths = $state(initialClipboard.map((x) => x.path));

  $effect(() => {
    try {
      localStorage.setItem('rc_clipboard_items', JSON.stringify(clipboardItems));
    } catch {}
  });

  let selectedItem = $state(null);
  let currentFolderItem = $state(null);
  let targetShares = $state([]);
  let fileVersions = $state([]);
  let versionsLoading = $state(false);
  let versionRestoreLoading = $state(false);
  let versionsError = $state('');
  let versionsSequence = 0;
  let lastVersionsKey = '';
  let shareLoading = $state(false);
  let copiedId = $state(null);
  let previewCache = $state({});
  let fullImageCache = $state({});
  let previewIndex = $state(-1);
  let dragDropAllowed = $derived(section === 'files' && previewIndex < 0);
  let draggingOver = $state(false);
  let dragCounter = 0;
  let uploadQueue = $state([]); // [{ id, name, percent, status: 'pending' | 'uploading' | 'done' | 'error' }]
  let contextMenu = $state({ item: null, x: 0, y: 0 });
  let trashConfirm = $state(null);
  let versionDeleteTarget = $state(null);
  let versionDeleteLoading = $state(false);
  let trashLoadSequence = 0;

  // Toasts (supports optional Undo action)
  let toasts = $state([]);
  let nextToastId = 1;
  function addToast(message, type = 'info', actionLabel = '', onAction = null, duration = 3200) {
    const id = nextToastId++;
    toasts = [...toasts, { id, message, type, actionLabel, onAction }];
    setTimeout(() => dismissToast(id), duration);
    return id;
  }
  function dismissToast(id) {
    toasts = toasts.filter((t) => t.id !== id);
  }

  $effect(() => {
    document.documentElement.setAttribute('data-skin', skin);
    localStorage.setItem('rc_skin', skin);
  });

  $effect(() => {
    document.documentElement.setAttribute('data-theme', theme);
    localStorage.setItem('rc_theme', theme);
  });

  $effect(() => {
    document.documentElement.setAttribute('data-accent', accent);
    localStorage.setItem('rc_accent', accent);
  });

  $effect(() => {
    localStorage.setItem('rc_always_checks', alwaysShowChecks ? '1' : '0');
  });

  // WebSocket live updates + connection status
  $effect(() => {
    if (!auth || !user) return;
    let ws;
    let retryTimer;
    let reloadTimer;
    let fileReloadTimer;
    let offlineTimer;
    let closedByEffect = false;
    let pathUpdates = false;

    const relates = (left, right) => {
      const a = String(left || '').replace(/^\/+|\/+$/g, '');
      const b = String(right || '').replace(/^\/+|\/+$/g, '');
      return !a || !b || a === b || a.startsWith(`${b}/`) || b.startsWith(`${a}/`);
    };

    function decodeBasicPass(header) {
      try {
        const raw = atob(header.replace(/^Basic\s+/i, ''));
        const idx = raw.indexOf(':');
        return idx >= 0 ? raw.slice(idx + 1) : '';
      } catch {
        return '';
      }
    }

    function connect() {
      if (closedByEffect) return;
      pathUpdates = false;
      const proto = window.location.protocol === 'https:' ? 'wss' : 'ws';
      try {
        ws = new WebSocket(`${proto}://${window.location.host}/ws`);
      } catch {
        if (!offlineTimer) offlineTimer = setTimeout(() => { wsOffline = true; }, 5000);
        retryTimer = setTimeout(connect, 4000);
        return;
      }

      ws.onopen = () => {
        ws.send(user);
        ws.send(decodeBasicPass(auth));
        ws.send('listen notify_file_paths');
      };
      ws.onmessage = (ev) => {
        const msg = String(ev.data || '');
        if (msg === 'authenticated') {
          clearTimeout(offlineTimer);
          offlineTimer = null;
          wsOffline = false;
        } else if (msg === 'err: Invalid credentials') {
          logout();
          return;
        } else if (msg.startsWith('notify_share ')) {
          let path = '';
          try {
            path = JSON.parse(msg.slice('notify_share '.length)).path || '';
          } catch {
            return;
          }
          const expectedSection = section;
          const expectedPath = currentPath;
          clearTimeout(reloadTimer);
          reloadTimer = setTimeout(() => {
            // A notification for another page must not cause a reload.
            if (section !== expectedSection || currentPath !== expectedPath) return;
            allShares = [];
            sharedWithMeList = [];
            if (['shares', 'shared_others', 'shared_me'].includes(expectedSection)) {
              switchSection(expectedSection);
            } else if (expectedSection === 'files' && (expectedPath === '' || relates(path, expectedPath))
              && !creatingFolder && !renamingPath) {
              loadDirectory(expectedPath, null, true);
            }
            // Trash and unrelated sections intentionally do nothing.
          }, 400);
        } else if (msg.startsWith('notify_file_path ')) {
          let events = [];
          try {
            events = JSON.parse(msg.slice('notify_file_path '.length)).paths || [];
          } catch {
            return;
          }
          if (!Array.isArray(events) || events.length === 0) return;
          pathUpdates = true;
          const expectedSection = section;
          const expectedPath = currentPath;
          const expectedItems = items.map((item) => item.path);
          const expectedShares = allShares.flatMap((share) => [share.path, share.file_target].filter(Boolean));
          clearTimeout(fileReloadTimer);
          fileReloadTimer = setTimeout(() => {
            if (section !== expectedSection || currentPath !== expectedPath) return;
            const relevant = events.some((event) => {
              const area = event.area || 'files';
              if (area === 'trash') return expectedSection === 'trash';
              if (area !== 'files') return false;
              if (expectedSection === 'files') return relates(event.path, expectedPath);
              if (['shares', 'shared_others', 'shared_me'].includes(expectedSection)) {
                return [...expectedItems, ...expectedShares]
                  .some((path) => relates(event.path, path));
              }
              return false;
            });
            if (!relevant) return;
            if (expectedSection === 'trash') {
              loadTrash(true);
            } else if (expectedSection === 'files' && !creatingFolder && !renamingPath) {
              loadDirectory(expectedPath, null, true);
            } else if (['shares', 'shared_others', 'shared_me'].includes(expectedSection)) {
              switchSection(expectedSection);
            }
          }, 400);
        } else if ((msg.startsWith('notify_file') || msg.includes('notify')) && !pathUpdates) {
          // Compatibility fallback for servers/clients without path events.
          clearTimeout(fileReloadTimer);
          fileReloadTimer = setTimeout(() => {
            if (section === 'trash') {
              loadTrash(true);
            } else if (section === 'files' && !creatingFolder && !renamingPath) {
              loadDirectory(currentPath, null, true);
            }
          }, 400);
        }
      };
      ws.onclose = () => {
        if (!closedByEffect) {
          if (!offlineTimer) offlineTimer = setTimeout(() => { wsOffline = true; }, 5000);
          retryTimer = setTimeout(connect, 4000);
        }
      };
      ws.onerror = () => {
        ws?.close();
      };
    }

    connect();
    return () => {
      closedByEffect = true;
      clearTimeout(retryTimer);
      clearTimeout(reloadTimer);
      clearTimeout(fileReloadTimer);
      clearTimeout(offlineTimer);
      ws?.close();
    };
  });

  function syncUrl(sec, path, state = {}, file = null, query = '', replace = false) {
    const clean = path ? path.split('/').map(encodeURIComponent).join('/') : '';
    const params = new URLSearchParams();
    if (file) params.set('file', file);
    if (query || sec === 'search') params.set('q', query);
    if (sec === 'files' || sec === 'search') {
      params.set('sort', sortBy);
      params.set('dir', sortDir);
      params.set('type', typeFilter);
      params.set('view', viewMode);
    }
    const queryString = params.toString();
    const hash = sec === 'files'
      ? `#/files${clean ? `/${clean}` : ''}${queryString ? `?${queryString}` : ''}`
      : `#/${sec}${queryString ? `?${queryString}` : ''}`;
    if (window.location.hash !== hash) {
      if (replace) {
        history.replaceState({ ...(history.state || {}), ...state }, '', hash);
      } else {
        history.pushState({ ...state }, '', hash);
      }
    }
  }

  function syncPreviewUrl(item = null) {
    if (section === 'files') {
      syncUrl('files', item?.path || currentPath);
      return;
    }
    syncUrl(
      section,
      '',
      {},
      item?.path || null,
      section === 'search' ? searchQuery.trim() : '',
    );
  }

  function isParentPath(parentPath, childPath) {
    if (!childPath || childPath === parentPath) return false;
    return parentPath ? childPath.startsWith(`${parentPath}/`) : true;
  }

  function childPathFromParent(parentPath, childPath) {
    if (!isParentPath(parentPath, childPath)) return null;
    const prefix = parentPath ? `${parentPath}/` : '';
    const first = childPath.slice(prefix.length).split('/')[0];
    return first ? `${prefix}${first}` : null;
  }

  function markCurrentEntryReturn(childPath) {
    history.replaceState(
      { ...(history.state || {}), returnSelection: childPath },
      '',
      window.location.href,
    );
  }

  async function applyHashRoute(fromHistory = false) {
    const sequence = ++routeSequence;
    routeReady = false;
    try {
      await applyHashRouteInternal(fromHistory);
    } finally {
      if (sequence === routeSequence) routeReady = true;
    }
  }

  async function applyHashRouteInternal(fromHistory = false) {
    const previousSection = section;
    const previousPath = currentPath;
    const raw = (window.location.hash || '').replace(/^#\/?/, '');
    const queryIndex = raw.indexOf('?');
    const route = queryIndex >= 0 ? raw.slice(0, queryIndex) : raw;
    const query = queryIndex >= 0 ? raw.slice(queryIndex + 1) : '';
    const params = new URLSearchParams(query);
    const filePath = params.get('file') || '';
    const routeSearchQuery = params.get('q') || '';
    if (route === 'search' || route === 'files' || route.startsWith('files/')) {
      const routeSort = params.get('sort');
      const routeDirection = params.get('dir');
      const routeType = params.get('type');
      const routeView = params.get('view');
      if (['name', 'date', 'size'].includes(routeSort)) sortBy = routeSort;
      if (['asc', 'desc'].includes(routeDirection)) sortDir = routeDirection;
      if (FILE_TYPE_FILTERS.some((filter) => filter.id === routeType)) typeFilter = routeType;
      if (['list', 'grid'].includes(routeView)) viewMode = routeView;
    }
    const openRouteFile = (list) => {
      const item = filePath ? list.find((entry) => entry.path === filePath && !entry.isDir) : null;
      if (item) openFile(item, { updateUrl: false });
      else if (previewIndex >= 0) closeImagePreview(false);
    };
    const loadFilesRoute = async (path) => {
      const restorePath = fromHistory && previousSection === 'files' && isParentPath(path, previousPath)
        ? history.state?.returnSelection || null
        : null;
      section = 'files';
      const result = await loadDirectory(path, null, false, {
        restorePath,
        updateUrl: !fromHistory && !filePath,
      });
      if (!result?.file && path && section === 'files' && currentPath === path && currentFolderItem?.path === path) {
        addRecentItem(currentFolderItem);
      }
      if (result?.file) {
        const file = result.file;
        const parentPath = file.path.includes('/')
          ? file.path.slice(0, file.path.lastIndexOf('/'))
          : '';
        await loadDirectory(parentPath, null, false, { updateUrl: false });
        if (section !== 'files' || currentPath !== parentPath) return;
        const item = items.find((entry) => entry.path === file.path && !entry.isDir) || file;
        openFile(item, { updateUrl: false });
        return;
      }
      if (section !== 'files' || currentPath !== path) return;
      openRouteFile(items);
    };
    if (!route || route === 'files') {
      await loadFilesRoute('');
    } else if (route.startsWith('files/')) {
      const p = route.slice('files/'.length).split('/').map(decodeURIComponent).join('/');
      await loadFilesRoute(p);
    } else if (route === 'search') {
      if (previewIndex >= 0) closeImagePreview(false);
      section = 'search';
      searchOpen = false;
      searchQuery = routeSearchQuery;
      selectedItem = null;
      checkedPaths = new Set();
      await loadSearchResultsPage({ reset: true, query: routeSearchQuery });
      if (section === 'search') openRouteFile(searchListItems);
    } else if (['recent', 'favorites', 'tags', 'shares', 'shared_others', 'shared_me', 'activity', 'trash'].includes(route)) {
      await switchSection(route, { updateUrl: false });
      if (section === route && filePath) openRouteFile(items);
    } else {
      await loadFilesRoute('');
    }
  }

  function gridVerticalTarget(direction) {
    const columns = window.innerWidth >= 1024 ? 5 : window.innerWidth >= 768 ? 4 : window.innerWidth >= 640 ? 3 : 2;
    const currentPath = selectedItem?.path;
    const folderIndex = folderItems.findIndex((item) => item.path === currentPath);
    const fileIndex = fileItems.findIndex((item) => item.path === currentPath);

    // After a reload or a view switch there may be no keyboard-current item.
    // Start from an edge instead of doing nothing until the user clicks a card.
    if (folderIndex < 0 && fileIndex < 0) {
      if (displayedItems.length === 0) return null;
      return direction === 'up' ? displayedItems[displayedItems.length - 1] : displayedItems[0];
    }

    if (folderIndex >= 0) {
      if (direction === 'down') {
        const next = folderIndex + columns;
        if (next < folderItems.length) return folderItems[next];
        const column = folderIndex % columns;
        return fileItems.length ? fileItems[Math.min(column, fileItems.length - 1)] : null;
      }
      const previous = folderIndex - columns;
      return previous >= 0 ? folderItems[previous] : null;
    }

    if (fileIndex >= 0) {
      if (direction === 'down') {
        const next = fileIndex + columns;
        return next < fileItems.length ? fileItems[next] : null;
      }
      const previous = fileIndex - columns;
      if (previous >= 0) return fileItems[previous];
      if (!folderItems.length) return null;
      // The first file row is below the last folder row. Stay in the same
      // column instead of jumping by a flat-list offset.
      const column = fileIndex % columns;
      const lastFolderRow = Math.floor((folderItems.length - 1) / columns) * columns;
      let target = lastFolderRow + column;
      if (target >= folderItems.length) target -= columns;
      return folderItems[target] || folderItems[folderItems.length - 1] || null;
    }
    return null;
  }

  function blockMainWindowKeys(e) {
    if (wsOffline) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    if (e.target instanceof Element && e.target.closest('input, textarea, [contenteditable="true"]')) return;
    const modalOpen = searchOpen || settingsOpen || shareModalOpen || detailsModalOpen || trashConfirm || versionDeleteTarget || previewIndex >= 0;
    if (!modalOpen || e.key === 'Escape' || (previewIndex >= 0 && (e.key === 'ArrowLeft' || e.key === 'ArrowRight'))) return;
    e.preventDefault();
    e.stopPropagation();
  }

  $effect(() => {
    const item = selectedItem;
    const shouldLoad = Boolean(
      auth && user && inspectorOpen && item && !item.isDir && item.fileId &&
      section !== 'trash' && section !== 'shares' && section !== 'activity' && checkedPaths.size <= 1,
    );
    const key = shouldLoad ? `${item.path}:${item.fileId}` : '';
    untrack(() => {
      if (!shouldLoad) {
        lastVersionsKey = '';
        versionsSequence += 1;
        fileVersions = [];
        versionsLoading = false;
        versionsError = '';
        return;
      }
      if (key === lastVersionsKey) return;
      lastVersionsKey = key;
      loadFileVersions(item);
    });
  });

  async function applyPublicHashRoute() {
    if (!publicShareToken) return;
    if (!publicShareInfo) {
      const infoRes = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/info`);
      if (!infoRes.ok) return;
      publicShareInfo = await infoRes.json();
    }
    if (publicShareInfo.itemType === 'file') {
      items = [{
        name: publicShareInfo.name,
        path: '',
        isDir: false,
        size: publicShareInfo.size || 0,
        lastModified: publicShareInfo.lastModified ? new Date(publicShareInfo.lastModified) : null,
        contentType: publicShareInfo.contentType || '',
      }];
      previewIndex = 0;
      routeReady = true;
      return;
    }
    const raw = (window.location.hash || '').replace(/^#\/?/, '');
    const qIdx = raw.indexOf('?');
    const route = qIdx >= 0 ? raw.slice(0, qIdx) : raw;
    const params = new URLSearchParams(qIdx >= 0 ? raw.slice(qIdx + 1) : '');
    const rSort = params.get('sort');
    const rDir = params.get('dir');
    const rType = params.get('type');
    const rView = params.get('view');
    if (['name', 'date', 'size'].includes(rSort)) sortBy = rSort;
    if (['asc', 'desc'].includes(rDir)) sortDir = rDir;
    if (FILE_TYPE_FILTERS.some((f) => f.id === rType)) typeFilter = rType;
    if (['list', 'grid'].includes(rView)) viewMode = rView;

    const targetPath = route.startsWith('files/')
      ? decodeURIComponent(route.slice(6)).replace(/^\/+|\/+$/g, '')
      : '';
    if (targetPath) {
      const tryDir = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/list?path=${encodeURIComponent(targetPath)}`);
      if (tryDir.ok) {
        if (previewIndex >= 0) closeImagePreview(false);
        await loadDirectory(targetPath, null, false, { updateUrl: false });
      } else {
        const parentDir = targetPath.includes('/') ? targetPath.slice(0, targetPath.lastIndexOf('/')) : '';
        await loadDirectory(parentDir, null, false, { updateUrl: false });
        await tick();
        const found = items.find((it) => it.path === targetPath || it.name === targetPath);
        if (found && !found.isDir) {
          openFile(found, { updateUrl: false });
        } else if (previewIndex >= 0) {
          closeImagePreview(false);
        }
      }
    } else {
      if (previewIndex >= 0) closeImagePreview(false);
      await loadDirectory('', null, false, { updateUrl: false });
    }
    routeReady = true;
  }

  onMount(() => {
    if (publicShareToken) {
      applyPublicHashRoute().catch(() => {});
    } else if (auth && user) {
      applyHashRoute();
    }

    let historyNavigation = false;
    const onPopState = () => {
      historyNavigation = true;
      if (publicShareToken) applyPublicHashRoute();
      else if (auth && user) applyHashRoute(true);
      setTimeout(() => { historyNavigation = false; }, 0);
    };
    const onHashChange = () => {
      if (historyNavigation) return;
      if (publicShareToken) applyPublicHashRoute();
      else if (auth && user) applyHashRoute(false);
    };
    window.addEventListener('popstate', onPopState);
    window.addEventListener('hashchange', onHashChange);

    const onKeyDown = (e) => {
      if (e.key === 'Shift') shiftHeld = true;
      if (e.key === 'Control' || e.key === 'Meta') ctrlHeld = true;
      const modalOpen = searchOpen || settingsOpen || shareModalOpen || detailsModalOpen || trashConfirm || versionDeleteTarget || previewIndex >= 0;
      if (modalOpen && e.key !== 'Escape') return;
      if ((e.ctrlKey || e.metaKey) && e.code === 'KeyK') {
        e.preventDefault();
        const searchInput = document.querySelector('.rc-search-input');
        if (searchInput) {
          searchInput.focus();
          searchInput.select?.();
        }
        return;
      }
      if (e.key === 'Escape') {
        if (marqueeSession) {
          onMarqueeUp();
          return;
        }
        if (shareModalOpen) {
          shareModalOpen = false;
          return;
        }
        if (detailsModalOpen) {
          detailsModalOpen = false;
          return;
        }
        if (settingsOpen) {
          settingsOpen = false;
          return;
        }
        if (searchOpen) {
          searchOpen = false;
          return;
        }
        if (versionDeleteTarget) {
          versionDeleteTarget = null;
          return;
        }
        if (previewIndex >= 0) {
          if (!(publicShareToken && publicShareInfo?.itemType === 'file')) {
            closeImagePreview();
          }
          return;
        }
        if (trashConfirm) {
          trashConfirm = null;
          return;
        }
        if (checkedPaths.size > 0) {
          checkedPaths = new Set();
          selMenuOpen = false;
        }
        previewIndex = -1;
        searchOpen = false;
        settingsOpen = false;
        shareModalOpen = false;
        newMenuOpen = false;
        bufferMenuOpen = false;
        userMenuOpen = false;
        sortMenuOpen = false;
        filterMenuOpen = false;
        mobileMenuOpen = false;
        return;
      }
      const tag = document.activeElement?.tagName?.toLowerCase();
      const inTagsList = section === 'tags' && !selectedTag;
      if (tag === 'input' || tag === 'textarea' || searchOpen || settingsOpen || shareModalOpen || detailsModalOpen || trashConfirm || versionDeleteTarget || contextMenu.item || selMenuOpen || previewIndex >= 0 || (!auth && !publicShareToken)) return;
      if (inTagsList) {
        if ((e.ctrlKey || e.metaKey) && e.code === 'KeyA') {
          e.preventDefault();
          return;
        }
        if (tagFolders.length === 0) return;
        if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
          e.preventDefault();
          const idx = tagFolders.findIndex((tf) => tf.tag === focusedTag);
          let nextIdx;
          if (idx < 0) nextIdx = e.key === 'ArrowUp' ? tagFolders.length - 1 : 0;
          else if (e.key === 'ArrowDown') nextIdx = Math.min(tagFolders.length - 1, idx + 1);
          else nextIdx = Math.max(0, idx - 1);
          const next = tagFolders[nextIdx];
          if (next) {
            focusedTag = next.tag;
            tick().then(() => {
              document.querySelector(`[data-tag="${CSS.escape(next.tag)}"]`)?.scrollIntoView({ block: 'nearest' });
            });
          }
          return;
        }
        if (e.key === 'Enter') {
          const target = focusedTag || tagFolders[0]?.tag;
          if (target) {
            e.preventDefault();
            focusedTag = target;
            selectedTag = target;
          }
          return;
        }
        return;
      }
      if (displayedItems.length === 0) {
        if (section === 'tags' && selectedTag && e.key === 'Backspace') {
          e.preventDefault();
          focusedTag = selectedTag;
          selectedTag = '';
          selectedItem = null;
          checkedPaths = new Set();
        }
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.code === 'KeyA') {
        e.preventDefault();
        checkedPaths = new Set(displayedItems.map((i) => i.path));
        return;
      }
      if (canEditCurrent && !isReadOnlyIncomingShare && section !== 'trash' && (e.ctrlKey || e.metaKey) && e.code === 'KeyX') {
        e.preventDefault();
        const targets = checkedPaths.size > 0 ? [...checkedPaths] : selectedItem ? [selectedItem.path] : [];
        if (targets.length > 0) cutItems(targets);
        return;
      }
      if (canEditCurrent && !isReadOnlyIncomingShare && section !== 'trash' && (e.ctrlKey || e.metaKey) && e.code === 'KeyV') {
        if (clipboardPaths.length > 0) {
          e.preventDefault();
          pasteItems();
        }
        return;
      }
      if (e.key === ' ') {
        e.preventDefault();
        const current = selectedItem || displayedItems[0];
        if (current) {
          if (!selectedItem) selectItem(current);
          const idx = displayedItems.findIndex((i) => i.path === current.path);
          toggleCheck(current.path, idx, false);
        }
        return;
      }
      if (canEditCurrent && !isReadOnlyIncomingShare && section !== 'trash' && e.key === 'F2' && selectedItem) {
        e.preventDefault();
        renamingPath = selectedItem.path;
        return;
      }

      if (e.key === 'ArrowDown' || e.key === 'ArrowUp' || (viewMode === 'grid' && (e.key === 'ArrowLeft' || e.key === 'ArrowRight'))) {
        e.preventDefault();
        const idx = displayedItems.findIndex((i) => i.path === selectedItem?.path);
        let nextIdx = idx < 0 ? 0 : idx;
        let nextItem;

        if (viewMode === 'grid' && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
          nextItem = gridVerticalTarget(e.key === 'ArrowDown' ? 'down' : 'up');
          if (!nextItem) return;
          nextIdx = displayedItems.findIndex((item) => item.path === nextItem.path);
        } else {
          if (idx < 0) {
            nextIdx = e.key === 'ArrowUp' || e.key === 'ArrowLeft'
              ? displayedItems.length - 1
              : 0;
          } else if (e.key === 'ArrowDown' || e.key === 'ArrowRight') {
            nextIdx = Math.min(displayedItems.length - 1, idx + 1);
          } else {
            nextIdx = Math.max(0, idx - 1);
          }
          nextItem = displayedItems[nextIdx];
        }
        if (!nextItem) return;
        if (e.shiftKey) {
          if (selectionAnchorIndex < 0) selectionAnchorIndex = idx >= 0 ? idx : nextIdx;
          const start = Math.min(selectionAnchorIndex, nextIdx);
          const end = Math.max(selectionAnchorIndex, nextIdx);
          const nextChecked = new Set();
          for (let i = start; i <= end; i++) {
            if (displayedItems[i]) nextChecked.add(displayedItems[i].path);
          }
          checkedPaths = nextChecked;
        } else {
          selectionAnchorIndex = nextIdx;
        }
        selectItem(nextItem);
        tick().then(() => {
          const el = document.querySelector(`[data-path="${CSS.escape(nextItem.path)}"]`);
          if (el && scrollContainerEl) {
            if (nextIdx === 0) {
              scrollContainerEl.scrollTop = 0;
            } else {
              const cRect = scrollContainerEl.getBoundingClientRect();
              const eRect = el.getBoundingClientRect();
              const lookAhead = 76; // ~2 rows buffer
              if (eRect.bottom + lookAhead > cRect.bottom) {
                scrollContainerEl.scrollTop += (eRect.bottom + lookAhead) - cRect.bottom;
              } else if (eRect.top - lookAhead < cRect.top) {
                scrollContainerEl.scrollTop -= cRect.top - (eRect.top - lookAhead);
              }
            }
          }
          // Keep DOM focus with the keyboard-current grid card. Otherwise the
          // clicked card keeps :focus-visible and focus-within styling.
          if (viewMode === 'grid' && selectedItem?.path === nextItem.path) {
            requestAnimationFrame(() => {
              if (selectedItem?.path !== nextItem.path) return;
              const target = document.querySelector(`[data-path="${CSS.escape(nextItem.path)}"]`);
              target?.focus({ preventScroll: true });
            });
          }
        });
      } else if (section !== 'trash' && e.key === 'Enter' && selectedItem) {
        e.preventDefault();
        if (selectedItem.isDir) openFolder(selectedItem);
        else openFile(selectedItem);
      } else if (section === 'tags' && selectedTag && e.key === 'Backspace') {
        e.preventDefault();
        focusedTag = selectedTag;
        selectedTag = '';
        selectedItem = null;
        checkedPaths = new Set();
      } else if (section === 'files' && e.key === 'Backspace' && currentPath) {
        e.preventDefault();
        const parent = currentPath.includes('/') ? currentPath.slice(0, currentPath.lastIndexOf('/')) : '';
        addRecentItem({ path: parent, isDir: true });
        loadDirectory(parent);
      }
    };

    const onKeyUp = (e) => {
      if (e.key === 'Shift') {
        shiftHeld = false;
        selectionAnchorIndex = -1;
      }
      if (e.key === 'Control' || e.key === 'Meta') ctrlHeld = false;
    };

    const onBlur = () => {
      shiftHeld = false;
      ctrlHeld = false;
      onMarqueeUp();
    };

    const onDocClick = (e) => {
      if (userMenuOpen && !e.target.closest('.profile-menu-wrap')) userMenuOpen = false;
      if (newMenuOpen && !e.target.closest('.new-btn-wrap')) newMenuOpen = false;
      if (bufferMenuOpen && !e.target.closest('.buffer-menu-wrap')) bufferMenuOpen = false;
      if (sortMenuOpen && !e.target.closest('.sort-menu-wrap')) sortMenuOpen = false;
      if (filterMenuOpen && !e.target.closest('.filter-menu-wrap')) filterMenuOpen = false;
      if (selMenuOpen && !e.target.closest('.sel-menu-wrap')) selMenuOpen = false;
    };

    const onDialogKeyDownCapture = (event) => {
      if (event.key !== 'Escape') return;
      const closeDialog = (close) => {
        event.preventDefault();
        event.stopImmediatePropagation();
        close();
      };
      if (shareModalOpen) closeDialog(() => { shareModalOpen = false; });
      else if (detailsModalOpen) closeDialog(() => { detailsModalOpen = false; });
      else if (settingsOpen) closeDialog(() => { settingsOpen = false; });
      else if (searchOpen) closeDialog(() => { searchOpen = false; });
      else if (versionDeleteTarget) closeDialog(() => { versionDeleteTarget = null; });
      else if (trashConfirm) closeDialog(() => { trashConfirm = null; });
    };

    window.addEventListener('keydown', onDialogKeyDownCapture, true);
    const onWinPointerDown = (e) => { lastPointer = { x: e.clientX, y: e.clientY }; };
    window.addEventListener('pointerdown', onWinPointerDown, true);
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    window.addEventListener('blur', onBlur);
    window.addEventListener('click', onDocClick);
    const preventControlDrag = (event) => {
      const target = event.target;
      if (target instanceof Element && target.closest('button, a[href]')) event.preventDefault();
    };
    window.addEventListener('dragstart', preventControlDrag, true);
    return () => {
      window.removeEventListener('popstate', onPopState);
      window.removeEventListener('hashchange', onHashChange);
      window.removeEventListener('keydown', onDialogKeyDownCapture, true);
      window.removeEventListener('pointerdown', onWinPointerDown, true);
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
      window.removeEventListener('blur', onBlur);
      window.removeEventListener('click', onDocClick);
      window.removeEventListener('dragstart', preventControlDrag, true);
    };
  });

  async function handleLogin(username, password) {
    loginError = '';
    loginLoading = true;
    try {
      const token = await verifyLogin(username, password);
      user = username;
      auth = token;
      localStorage.setItem('rc_user', user);
      localStorage.setItem('rc_auth', auth);
      await applyHashRoute();
    } catch (err) {
      loginError = err.message || 'Sign in failed';
    } finally {
      loginLoading = false;
    }
  }

  function parseQrConfirmHash() {
    const m = (window.location.hash || '').match(/^#\/qr-confirm\?token=([^&]+)/);
    return m ? decodeURIComponent(m[1]) : '';
  }

  let qrConfirmToken = $state(parseQrConfirmHash());
  let qrConfirmBusy = $state(false);
  let qrConfirmDone = $state(false);
  let qrConfirmError = $state('');

  $effect(() => {
    const onHash = () => {
      const t = parseQrConfirmHash();
      if (t) {
        qrConfirmToken = t;
        qrConfirmDone = false;
        qrConfirmError = '';
      }
    };
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  });

  async function confirmQrSignIn() {
    if (!qrConfirmToken || !auth) return;
    qrConfirmBusy = true;
    qrConfirmError = '';
    try {
      const res = await fetch('/api/qr-login/confirm', {
        method: 'POST',
        headers: {
          Authorization: auth.startsWith('Basic ') ? auth : `Basic ${auth}`,
          'Content-Type': 'application/json',
        },
        body: JSON.stringify({ token: qrConfirmToken }),
      });
      if (!res.ok) {
        const data = await res.json().catch(() => ({}));
        throw new Error(data.error || `Confirmation failed (${res.status})`);
      }
      qrConfirmDone = true;
      setTimeout(() => {
        qrConfirmToken = '';
        qrConfirmDone = false;
        window.location.hash = '#/files';
      }, 1500);
    } catch (err) {
      qrConfirmError = err.message || 'Failed to confirm sign-in';
    } finally {
      qrConfirmBusy = false;
    }
  }

  function dismissQrConfirm() {
    qrConfirmToken = '';
    qrConfirmDone = false;
    qrConfirmError = '';
    window.location.hash = '#/files';
  }

  function logout() {
    directoryLoadSequence += 1;
    onMarqueeUp();
    auth = '';
    user = '';
    wsOffline = false;
    items = [];
    trashItems = [];
    trashConfirm = null;
    selectedItem = null;
    previewIndex = -1;
    inspectorOpen = false;
    userMenuOpen = false;
    checkedPaths = new Set();
    clearClipboard();
    bufferMenuOpen = false;
    localStorage.removeItem('rc_user');
    localStorage.removeItem('rc_auth');
  }

  const inFlightPreview = new Set();
  const inFlightFull = new Set();
  const previewQueue = [];
  const PREVIEW_CONCURRENCY = 4;
  const PREVIEW_EXTENSIONS = new Set(['jpg', 'jpeg', 'png', 'gif', 'webp', 'bmp']);
  const VIDEO_EXTENSIONS = new Set(['mp4', 'webm', 'ogg', 'ogv', 'mov', 'm4v', 'mkv', 'avi', 'mpeg', 'mpg']);
  let activePreviewRequests = 0;

  function canGeneratePreview(item) {
    const extension = item?.name?.includes('.') ? item.name.split('.').pop().toLowerCase() : '';
    return PREVIEW_EXTENSIONS.has(extension);
  }

  function previewUrl(item) {
    // Path-based lookup also works for search results, which do not have a fileId.
    // Encoding the complete file parameter keeps spaces and reserved characters intact.
    const file = encodeURIComponent(`files/${user}/${item.path}`);
    return `/index.php/core/preview?file=${file}&x=256&y=256`;
  }

  function pumpPreviewQueue() {
    while (activePreviewRequests < PREVIEW_CONCURRENCY && previewQueue.length > 0) {
      const item = previewQueue.shift();
      if (!item || previewCache[item.path] || inFlightPreview.has(item.path)) continue;
      inFlightPreview.add(item.path);
      activePreviewRequests += 1;
      fetchPreviewBlob(auth, previewUrl(item))
        .then((blobUrl) => {
          if (blobUrl) previewCache = { ...previewCache, [item.path]: blobUrl };
        })
        .catch(() => {})
        .finally(() => {
          inFlightPreview.delete(item.path);
          activePreviewRequests -= 1;
          pumpPreviewQueue();
        });
    }
  }

  function ensurePreview(item) {
    if (section === 'trash' || !item || item.isDir || !isImage(item) || !canGeneratePreview(item)
      || previewCache[item.path] || inFlightPreview.has(item.path)
      || previewQueue.some((queued) => queued.path === item.path)) return;
    if (publicShareToken) {
      const p = item.path || '';
      previewCache = {
        ...previewCache,
        [item.path]: p
          ? `/s/${encodeURIComponent(publicShareToken)}/preview?path=${encodeURIComponent(p)}`
          : `/s/${encodeURIComponent(publicShareToken)}/preview`,
      };
      return;
    }
    previewQueue.push(item);
    pumpPreviewQueue();
  }

  async function ensureFullImage(item) {
    if (section === 'trash' || !item || item.isDir || !isImage(item) || fullImageCache[item.path] || inFlightFull.has(item.path)) return;
    inFlightFull.add(item.path);
    try {
      const blobUrl = await fetchPreviewBlob(auth, fileUrl(item));
      if (blobUrl) fullImageCache = { ...fullImageCache, [item.path]: blobUrl };
    } finally {
      inFlightFull.delete(item.path);
    }
  }

  async function loadVideo(item) {
    if (section === 'trash' || !item || !isVideo(item)) return null;
    try {
      return await fetchPreviewBlob(auth, fileUrl(item));
    } catch {
      return null;
    }
  }

  async function loadFileVersions(item) {
    const sequence = ++versionsSequence;
    fileVersions = [];
    versionsError = '';
    if (publicShareToken || !item?.fileId || item.isDir) {
      versionsLoading = false;
      return;
    }
    versionsLoading = true;
    try {
      const versions = await listFileVersions(auth, user, item.fileId, item.lastModified);
      if (sequence !== versionsSequence) return;
      fileVersions = versions;
    } catch (err) {
      if (sequence !== versionsSequence) return;
      versionsError = err.message || 'Failed to load versions';
    } finally {
      if (sequence === versionsSequence) versionsLoading = false;
    }
  }

  async function loadDirectory(path, folderObj = null, preserveSelection = false, options = {}) {
    const sequence = ++directoryLoadSequence;
    const restorePath = options.restorePath || null;
    const prevSelectedPath = preserveSelection ? selectedItem?.path : null;
    const prevChecked = preserveSelection ? new Set(checkedPaths) : null;
    const prevScrollTop = preserveSelection ? (scrollContainerEl?.scrollTop || 0) : 0;
    loading = !preserveSelection;
    errorMsg = '';
    const previousPath = currentPath;
    currentPath = path;
    if (previousPath !== path || !preserveSelection) currentFolderItem = null;
    if (options.updateUrl !== false && !(preserveSelection && previewIndex >= 0)) {
      syncUrl('files', path, options.historyState || {});
    }
    if (publicShareToken) {
      try {
        const cleanPath = (path || '').replace(/^\/+|\/+$/g, '');
        const q = cleanPath ? `?path=${encodeURIComponent(cleanPath)}` : '';
        const res = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/list${q}`);
        if (res.ok && sequence === directoryLoadSequence) {
          const data = await res.json();
          items = (data.items || []).map((it) => ({
            ...it,
            lastModified: it.lastModified ? new Date(it.lastModified) : null,
          }));
          if (!preserveSelection) {
            selectedItem = null;
            checkedPaths = new Set();
            if (scrollContainerEl) scrollContainerEl.scrollTop = 0;
          }
        }
      } catch (err) {
        if (sequence === directoryLoadSequence) errorMsg = err.message || 'Failed to load folder';
      } finally {
        if (sequence === directoryLoadSequence) loading = false;
      }
      return;
    }
    newMenuOpen = false;
    bufferMenuOpen = false;
    if (!preserveSelection) {
      items = [];
      checkedPaths = new Set();
      lastCheckedPath = '';
      if (folderObj) selectItem(folderObj);
      else {
        selectedItem = null;
        targetShares = [];
        itemActivity = [];
      }
    }
    try {
      const norm = path.replace(/^\/+|\/+$/g, '');
      const refreshShares = norm === '' || preserveSelection;
      const [result, sharesList, incomingList] = await Promise.all([
        listFiles(user, auth, path, { includeSelf: true }),
        (!refreshShares && allShares.length > 0) ? Promise.resolve(allShares) : listShares(auth).catch(() => []),
        (!refreshShares && sharedWithMeList.length > 0) ? Promise.resolve(sharedWithMeList) : listSharedWithMe(auth).catch(() => []),
      ]);
      if (sequence !== directoryLoadSequence) return;
      const normalizedPath = norm;
      const self = normalizedPath
        ? result.items.find((entry) => entry.path === normalizedPath)
        : null;
      currentFolderItem = self?.isDir ? self : null;
      if (self && !self.isDir) return { file: self };
      const directoryItems = result.items.filter((entry) => entry.path !== normalizedPath);
      if (refreshShares || (allShares.length === 0 && sharesList.length > 0)) allShares = sharesList;
      if (refreshShares || (sharedWithMeList.length === 0 && incomingList.length > 0)) sharedWithMeList = incomingList;
      const incomingMap = new Map();
      for (const s of incomingList) {
        const sp = (s.file_target || s.path || '').replace(/^\/+|\/+$/g, '');
        if (!sp) continue;
        incomingMap.set(sp, {
          owner: s.uid_file_owner || s.uid_owner || '',
          canDelete: Boolean(s.can_delete ?? ((Number(s.permissions) & 8) !== 0)),
        });
      }
      const shareMap = new Map();
      for (const s of sharesList) {
        const sp = (s.path || '').replace(/^\/+|\/+$/g, '');
        if (!sp) continue;
        if (!shareMap.has(sp)) shareMap.set(sp, { hasLink: false, users: [] });
        const entry = shareMap.get(sp);
        if (s.share_type === 3) entry.hasLink = true;
        else if (s.share_with) entry.users.push(s.share_with_displayname || s.share_with);
      }
      if (currentFolderItem) {
        const info = shareMap.get(normalizedPath);
        const topSeg = normalizedPath.split('/')[0];
        const inc = incomingMap.get(topSeg);
        const incOwner = inc?.owner || '';
        currentFolderItem = {
          ...currentFolderItem,
          hasShareLink: info?.hasLink || false,
          sharedWith: info?.users || [],
          sharedBy: incOwner,
          canDelete: inc ? inc.canDelete : true,
        };
      }
      items = directoryItems.map((it) => {
        const info = shareMap.get(it.path);
        const inc = incomingMap.get(it.path);
        const incOwner = inc?.owner || '';
        return info || incOwner
          ? {
              ...it,
              hasShareLink: info?.hasLink || false,
              sharedWith: info?.users || [],
              sharedBy: incOwner,
              canDelete: inc ? inc.canDelete : true,
            }
          : it;
      });
      if (preserveSelection) {
        const existingPaths = new Set(items.map((it) => it.path));
        checkedPaths = new Set([...(prevChecked || [])].filter((p) => existingPaths.has(p)));
        if (prevSelectedPath) {
          const found = items.find((it) => it.path === prevSelectedPath);
          selectedItem = found || null;
        }
        await tick();
        if (scrollContainerEl) scrollContainerEl.scrollTop = prevScrollTop;
      } else {
        if (scrollContainerEl) scrollContainerEl.scrollTop = 0;
        if (restorePath) {
          const restoredIndex = items.findIndex((item) => item.path === restorePath);
          if (restoredIndex >= 0) {
            const restored = items[restoredIndex];
            selectItem(restored);
            selectionAnchorIndex = restoredIndex;
            await tick();
            document.querySelector(`[data-path="${CSS.escape(restored.path)}"]`)?.scrollIntoView({ block: 'nearest' });
          }
        }
      }
      if (result.quotaUsed >= 0) quotaUsed = result.quotaUsed;
      if (result.quotaAvailable >= 0) quotaAvailable = result.quotaAvailable;
    } catch (err) {
      if (sequence !== directoryLoadSequence) return;
      if (/401|Invalid username or password|Unauthorized/i.test(err?.message || '')) {
        logout();
        return;
      }
      errorMsg = err.message;
      addToast(err.message, 'error');
    } finally {
      if (sequence === directoryLoadSequence) loading = false;
    }
  }

  function addRecentItem(item) {
    const path = item?.path || '';
    if (!path) return;
    const entry = {
      ...item,
      path,
      name: item.name || path.split('/').filter(Boolean).pop() || path,
      isDir: !!item.isDir,
      lastModified: item.lastModified || new Date(),
    };
    recentClientUpdated = true;
    recentFiles = [
      entry,
      ...recentFiles.filter((recent) => recent.path !== path),
    ].slice(0, 60);
    if (section === 'recent') items = recentFiles;
  }

  function openFolder(item) {
    if (section === 'trash') {
      selectItem(item);
      return;
    }
    addRecentItem(item);
    const fromFiles = section === 'files';
    const fromPath = currentPath;
    if (fromFiles && item.isDir && isParentPath(fromPath, item.path)) {
      markCurrentEntryReturn(item.path);
    }
    section = 'files';
    loadDirectory(item.path, null, false, {
      historyState: fromFiles && item.isDir && isParentPath(fromPath, item.path)
        ? { openedFromFolder: true, fromPath }
        : {},
    });
  }

  function navigateFromBreadcrumb(path) {
    if (previewIndex >= 0) closeImagePreview(false);
    addRecentItem({ path, isDir: true });
    const restorePath = history.state?.openedFromFolder
      ? childPathFromParent(path, currentPath)
      : null;
    loadDirectory(path, null, false, { restorePath });
  }

  function closeImagePreview(updateUrl = true) {
    const wasOpen = previewIndex >= 0;
    previewIndex = -1;
    inspectorOpen = false;
    if (wasOpen && updateUrl) syncPreviewUrl();
  }

  function openPreviewFolder(path) {
    closeImagePreview(false);
    addRecentItem({ path, isDir: true });
    section = 'files';
    loadDirectory(path);
  }

  function closeInspector() {
    if (previewIndex < 0) inspectorOpen = false;
  }

  function openFile(item, options = {}) {
    if (section === 'trash') {
      selectItem(item);
      return;
    }
    addRecentItem(item);
    ensurePreview(item);
    inspectorOpen = true;
    const idx = previewItems.findIndex((i) => i.path === item.path);
    previewIndex = idx >= 0 ? idx : 0;
    selectItem(item);
    if (options.updateUrl !== false) syncPreviewUrl(item);
  }

  async function loadTrash(preserveSelection = false) {
    if (section !== 'trash') return;
    const sequence = ++trashLoadSequence;
    const previousChecked = preserveSelection ? new Set(checkedPaths) : null;
    const previousSelected = preserveSelection ? selectedItem?.path : null;
    loading = true;
    errorMsg = '';
    try {
      const raw = await listTrash(user, auth);
      if (sequence !== trashLoadSequence || section !== 'trash') return;
      trashItems = raw;
      if (preserveSelection) {
        const existing = new Set(trashItems.map((item) => item.path));
        checkedPaths = new Set([...(previousChecked || [])].filter((path) => existing.has(path)));
        selectedItem = previousSelected ? trashItems.find((item) => item.path === previousSelected) || null : null;
      } else {
        checkedPaths = new Set();
        selectedItem = null;
      }
    } catch (err) {
      if (sequence !== trashLoadSequence || section !== 'trash') return;
      errorMsg = err.message;
      addToast(err.message, 'error');
    } finally {
      if (sequence === trashLoadSequence && section === 'trash') loading = false;
    }
  }

  async function switchSection(sec, options = {}) {
    const sequence = ++directoryLoadSequence;
    if (previewIndex >= 0) closeImagePreview(false);
    trashLoadSequence += 1;
    if (sec !== 'trash' && sortBy === 'originalPath') sortBy = 'name';
    section = sec;
    if (sec !== 'files' && sec !== 'tags') items = [];
    errorMsg = '';
    selectedTag = '';
    if (options.updateUrl !== false) syncUrl(sec, sec === 'files' ? '' : currentPath);
    selectedItem = null;
    targetShares = [];
    itemActivity = [];
    newMenuOpen = false;
    bufferMenuOpen = false;
    checkedPaths = new Set();
    lastCheckedPath = '';
    if (sec === 'files' || sec === 'tags') {
      await loadDirectory(sec === 'files' ? '' : currentPath, null, false, {
        updateUrl: options.updateUrl !== false,
      });
      if (sec === 'tags') {
        try {
          tagsMap = await fetchServerTags(auth);
          const existing = new Set(items.map((it) => it.path));
          const missing = Object.keys(tagsMap).filter((p) => (tagsMap[p] || []).length > 0 && !existing.has(p));
          if (missing.length > 0) {
            const extra = await Promise.all(
              missing.map((p) =>
                listFiles(user, auth, p, { includeSelf: true })
                  .then((r) => (r.items || []).find((it) => it.path === p) || null)
                  .catch(() => null)
              )
            );
            const resolved = extra.filter(Boolean);
            if (resolved.length > 0 && section === 'tags') {
              items = [...items, ...resolved];
            }
          }
        } catch {}
      }
      if (sec !== 'files' && options.updateUrl !== false) syncUrl(sec, currentPath);
    } else if (sec === 'favorites') {
      currentPath = '';
      currentFolderItem = null;
      loading = true;
      try {
        const favoriteItems = await listFavorites(user, auth);
        if (sequence === directoryLoadSequence && section === sec) items = favoriteItems;
      } catch (err) {
        if (sequence === directoryLoadSequence && section === sec) {
          errorMsg = err.message;
          addToast(err.message, 'error');
        }
      } finally {
        if (sequence === directoryLoadSequence && section === sec) loading = false;
      }
      if (options.updateUrl !== false) syncUrl(sec, '');
    } else if (sec === 'recent') {
      if (sortBy === 'name' && sortDir === 'asc') {
        sortBy = 'date';
        sortDir = 'desc';
      }
      items = recentFiles;
      loading = false;
    } else if (sec === 'shares' || sec === 'shared_others' || sec === 'shared_me') {
      loading = true;
      try {
        const [raw, rootRes] = await Promise.all([
          sec === 'shared_me' ? listSharedWithMe(auth) : listShares(auth),
          listFiles(user, auth, '').catch(() => ({ items: [] })),
        ]);
        const metaByPath = new Map((rootRes.items || []).map((it) => [it.path, it]));
        if (section !== sec) return;
        if (sec === 'shared_me') sharedWithMeList = raw;
        else allShares = raw;
        const map = new Map();
        for (const s of raw) {
          const key = (sec === 'shared_me'
            ? (s.file_target || s.path || String(s.id))
            : (s.path || s.file_target || String(s.id))
          ).replace(/^\/+/, '');
          const meta = metaByPath.get(key);
          if (!map.has(key)) {
            map.set(key, {
              name: meta?.name || key.split('/').filter(Boolean).pop() || key,
              path: key,
              isDir: meta ? meta.isDir : s.item_type === 'folder',
              size: meta?.size ?? (s.size || 0),
              lastModified: meta?.lastModified || (s.stime ? new Date(s.stime * 1000) : null),
              contentType: meta?.contentType || s.mimetype || '',
              fileId: meta?.fileId || (s.item_source ? String(s.item_source) : ''),
              favorite: meta?.favorite || false,
              hasShareLink: false,
              sharedWith: [],
              sharedBy: sec === 'shared_me' ? (s.uid_file_owner || s.uid_owner || '') : '',
              canDelete: sec === 'shared_me' ? Boolean(s.can_delete ?? ((Number(s.permissions) & 8) !== 0)) : true,
            });
          }
          const entry = map.get(key);
          if (s.token) entry.hasShareLink = true;
          if (sec !== 'shared_me' && s.share_with && !entry.sharedWith.includes(s.share_with)) entry.sharedWith.push(s.share_with);
        }
        items = [...map.values()];
      } finally {
        if (section === sec) loading = false;
      }
    } else if (sec === 'activity') {
      loading = true;
      try {
        activityList = await fetchActivity(auth);
      } finally {
        loading = false;
      }
    } else if (sec === 'trash') {
      if (sortBy === 'name' && sortDir === 'asc') {
        sortBy = 'date';
        sortDir = 'desc';
      }
      await loadTrash();
    }
  }

  let inspectorFetchTimer;
  function loadInspectorDetails(item) {
    clearTimeout(inspectorFetchTimer);
    if (publicShareToken || section === 'trash' || !item || !inspectorOpen) return;
    inspectorFetchTimer = setTimeout(async () => {
      shareLoading = true;
      try {
        const [shares, act] = await Promise.all([
          listShares(auth, item.path),
          item.fileId ? fetchActivity(auth, item.fileId) : Promise.resolve([]),
        ]);
        if (selectedItem?.path === item.path) {
          targetShares = shares;
          itemActivity = act;
        }
      } finally {
        shareLoading = false;
      }
    }, 180);
  }

  function selectItem(item) {
    selectedItem = item;
    if (!shareModalOpen) targetShares = [];
    itemActivity = [];
    if (section === 'trash') return;
    if (previewIndex < 0) ensurePreview(item);
    if (inspectorOpen) {
      loadInspectorDetails(item);
    }
  }

  function toggleSort(col) {
    if (sortBy === col) sortDir = sortDir === 'asc' ? 'desc' : 'asc';
    else {
      sortBy = col;
      sortDir = col === 'date' ? 'desc' : 'asc';
    }
  }

  function toggleCheck(path, _index, withShift = false) {
    const next = new Set(checkedPaths);
    if (withShift) {
      const anchorPath = lastCheckedPath || selectedItem?.path || path;
      const anchorIdx = displayedItems.findIndex((i) => i.path === anchorPath);
      const targetIdx = displayedItems.findIndex((i) => i.path === path);
      if (anchorIdx >= 0 && targetIdx >= 0) {
        const start = Math.min(anchorIdx, targetIdx);
        const end = Math.max(anchorIdx, targetIdx);
        for (let i = start; i <= end; i++) {
          if (displayedItems[i]) next.add(displayedItems[i].path);
        }
      } else {
        next.add(path);
      }
      lastCheckedPath = path;
    } else {
      if (next.has(path)) next.delete(path);
      else next.add(path);
      lastCheckedPath = path;
    }
    checkedPaths = next;
  }

  function toggleAll() {
    if (checkedPaths.size === displayedItems.length) {
      checkedPaths = new Set();
    } else {
      checkedPaths = new Set(displayedItems.map((i) => i.path));
    }
  }

  function openSelectionMenu(event) {
    event.stopPropagation();
    contextMenu = { item: null, x: 0, y: 0 };
    selMenuFromPanel = true;
    selMenuPointer = { x: event.clientX, y: event.clientY };
    selMenuOpen = true;
  }

  function openFileContextMenu(event, item) {
    if (section === 'trash') {
      selMenuOpen = false;
      selMenuPointer = null;
      selectItem(item);
      contextMenu = { item, x: event.clientX, y: event.clientY };
      return;
    }

    const useSelectionMenu = checkedPaths.size > 0;
    selectItem(item);
    if (useSelectionMenu) {
      contextMenu = { item: null, x: 0, y: 0 };
      selMenuFromPanel = false;
      selMenuPointer = { x: event.clientX, y: event.clientY };
      selMenuOpen = true;
    } else {
      selMenuOpen = false;
      selMenuPointer = null;
      contextMenu = { item, x: event.clientX, y: event.clientY };
    }
  }

  function clearClipboard() {
    clipboardPaths = [];
    clipboardItems = [];
  }

  let lastPointer = { x: 0, y: 0 };

  function animateFlyToBuffer(paths, fromCounter = false, origin = null) {
    const target = document.querySelector('[data-testid="buffer-button"]');
    if (!target) return;
    const tRect = target.getBoundingClientRect();
    const tx = tRect.left + tRect.width / 2;
    const ty = tRect.top + tRect.height / 2;
    const visibleEls = [];
    if (origin && Number.isFinite(origin.x) && Number.isFinite(origin.y)) {
      visibleEls.push({ r: { left: origin.x - 16, top: origin.y - 14, height: 28 } });
    } else if (fromCounter === 'pointer' && lastPointer.x > 0 && lastPointer.y > 0) {
      visibleEls.push({ r: { left: lastPointer.x - 16, top: lastPointer.y - 14, height: 28 } });
    } else if (fromCounter === 'inspector') {
      const btnEl = document.querySelector('[data-testid="inspector-add-to-buffer"]');
      if (btnEl) visibleEls.push({ r: btnEl.getBoundingClientRect() });
    } else if (fromCounter) {
      const counterEl = document.querySelector('[data-testid="selection-panel"] .rc-sel-badge') || document.querySelector('[data-testid="selection-panel"]');
      if (counterEl) visibleEls.push({ r: counterEl.getBoundingClientRect() });
    } else {
      const cRect = scrollContainerEl?.getBoundingClientRect() || { top: 0, bottom: window.innerHeight };
      for (const p of paths) {
        const el = document.querySelector(`[data-path="${CSS.escape(p)}"]`);
        if (!el) continue;
        const r = el.getBoundingClientRect();
        if (r.width > 0 && r.height > 0 && r.bottom > cRect.top && r.top < cRect.bottom) {
          const clampedTop = Math.max(cRect.top + 12, Math.min(cRect.bottom - 12, r.top + r.height / 2)) - r.height / 2;
          visibleEls.push({ r: { left: r.left, top: clampedTop, height: r.height } });
          if (visibleEls.length >= 4) break;
        }
      }
    }
    visibleEls.forEach(({ r }, idx) => {
      const ghost = document.createElement('div');
      ghost.style.cssText = `position:fixed;left:${r.left + 16}px;top:${r.top + r.height / 2 - 14}px;width:28px;height:28px;border-radius:8px;background:var(--accent);color:var(--accent-on-solid);display:flex;align-items:center;justify-content:center;font-size:12px;font-weight:600;opacity:0.95;z-index:200;pointer-events:none;box-shadow:0 8px 20px rgba(0,0,0,0.22);`;
      ghost.textContent = paths.length > 1 && idx === 0 ? String(paths.length) : '';
      document.body.appendChild(ghost);
      const dx = tx - (r.left + 30);
      const dy = ty - (r.top + r.height / 2);
      const anim = ghost.animate(
        [
          { transform: 'translate(0, 0) scale(1)', opacity: 0.95 },
          { transform: `translate(${dx * 0.5}px, ${dy * 0.5 - 18}px) scale(0.85)`, opacity: 0.9, offset: 0.5 },
          { transform: `translate(${dx}px, ${dy}px) scale(0.35)`, opacity: 0 },
        ],
        { duration: 950, delay: idx * 80, easing: 'cubic-bezier(0.22, 1, 0.36, 1)', fill: 'forwards' },
      );
      anim.onfinish = () => ghost.remove();
    });
  }

  function cutItems(paths, fromCounter = false, origin = null) {
    if (!paths || paths.length === 0) return;
    animateFlyToBuffer(paths, fromCounter, origin);
    const knownItems = [...items, ...displayedItems, ...searchListItems];
    clipboardPaths = [...paths];
    clipboardItems = clipboardPaths.map((path) => {
      const item = knownItems.find((candidate) => candidate.path === path)
        || (selectedItem?.path === path ? selectedItem : null)
        || (contextMenu.item?.path === path ? contextMenu.item : null);
      return {
        path,
        name: item?.name || path.split('/').filter(Boolean).pop() || path,
        isDir: Boolean(item?.isDir),
      };
    });
    checkedPaths = new Set();
  }

  async function pasteItems() {
    if (clipboardPaths.length === 0) return;
    busy = true;
    try {
      const moves = clipboardPaths
        .map((fromPath) => {
          const name = fromPath.split('/').pop();
          const toPath = currentPath ? `${currentPath}/${name}` : name;
          return { fromPath, toPath };
        })
        .filter(({ fromPath, toPath }) => fromPath !== toPath);
      if (publicShareToken) {
        const res = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/move`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ sources: moves.map((m) => m.fromPath), destDir: currentPath }),
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Move failed');
        clearClipboard();
        bufferMenuOpen = false;
        addToast(`Moved ${moves.length} item(s) here`, 'success');
        await loadDirectory(currentPath);
        return;
      }
      const results = await moveItems(user, auth, moves);
      const moved = results.filter(Boolean).length;
      const failed = results.length - moved;
      clearClipboard();
      bufferMenuOpen = false;
      if (failed > 0) addToast(`Moved ${moved}, ${failed} failed`, 'error');
      else addToast(`Moved ${moved} item(s) here`, 'success');
      await loadDirectory(currentPath);
    } finally {
      busy = false;
    }
  }

  function handleBulkDelete() {
    if (checkedItems.length === 0) return;
    scheduleDelete(checkedItems);
  }

  function handleCreateFolder() {
    newMenuOpen = false;
    if (previewIndex >= 0) previewIndex = -1;
    viewMode = 'list';
    creatingFolder = true;
  }

  async function commitNewFolder(name) {
    creatingFolder = false;
    const trimmed = name.trim();
    if (!trimmed) return;
    busy = true;
    const target = currentPath ? `${currentPath}/${trimmed}` : trimmed;
    try {
      if (publicShareToken) {
        const res = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/mkdir`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ path: currentPath, name: trimmed }),
        });
        if (!res.ok) throw new Error(await res.text().catch(() => '') || 'Failed to create folder');
      } else {
        await createFolder(user, auth, target);
      }
      addToast(`Created folder "${trimmed}"`, 'success');
      await loadDirectory(currentPath);
      const created = items.find((i) => i.path === target || i.name === trimmed);
      if (created) {
        selectItem(created);
        await tick();
        document.querySelector(`[data-path="${CSS.escape(created.path)}"]`)?.scrollIntoView({ block: 'nearest' });
      }
    } catch (err) {
      addToast(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  let uploadSeq = 1;
  let uploadingNow = false;
  let pendingUploadFiles = [];
  let uploadAbortController = null;
  let uploadResetTimer = null;

  let uploadBanner = $derived.by(() => {
    const total = uploadQueue.length;
    if (total === 0) return { open: false, status: 'active', text: '', percent: 0 };
    const active = uploadQueue.some((q) => q.status === 'pending' || q.status === 'uploading');
    const errors = uploadQueue.filter((q) => q.status === 'error').length;
    const done = uploadQueue.filter((q) => q.status === 'done').length;
    const totalBytes = uploadQueue.reduce((acc, q) => acc + (Number(q.size) || 0), 0);
    const loadedBytes = uploadQueue.reduce((acc, q) => acc + (Number(q.loaded) || 0), 0);
    const sumPct = uploadQueue.reduce((acc, q) => acc + (Number(q.percent) || 0), 0);
    const pct = totalBytes > 0
      ? Math.min(100, Math.round((loadedBytes / totalBytes) * 100))
      : Math.round(sumPct / total);
    if (active) {
      return {
        open: true,
        status: 'active',
        text: `Uploading ${total} ${total === 1 ? 'file' : 'files'} · ${pct}%`,
        percent: pct,
      };
    }
    if (errors > 0) {
      return {
        open: true,
        status: 'error',
        text: done > 0
          ? `Uploaded ${done} · ${errors} ${errors === 1 ? 'error' : 'errors'}`
          : `Upload failed (${errors} ${errors === 1 ? 'error' : 'errors'})`,
        percent: 100,
      };
    }
    return {
      open: true,
      status: 'done',
      text: `Uploaded ${done} ${done === 1 ? 'file' : 'files'}`,
      percent: 100,
    };
  });

  function cancelOrCloseUpload() {
    clearTimeout(uploadResetTimer);
    if (uploadingNow) {
      pendingUploadFiles = [];
      uploadAbortController?.abort();
      uploadQueue = [];
      addToast('Upload cancelled', 'info');
    } else {
      uploadQueue = [];
    }
  }

  async function collectDroppedEntries(entry, basePath, dirs, files) {
    if (entry.isFile) {
      await new Promise((resolve) => {
        entry.file((file) => {
          files.push({ file, target: basePath ? `${basePath}/${file.name}` : file.name });
          resolve();
        }, resolve);
      });
    } else if (entry.isDirectory) {
      const dirPath = basePath ? `${basePath}/${entry.name}` : entry.name;
      dirs.push(dirPath);
      const reader = entry.createReader();
      let allEntries = [];
      let batch;
      do {
        batch = await new Promise((resolve) => reader.readEntries(resolve, () => resolve([])));
        allEntries = allEntries.concat(batch);
      } while (batch.length > 0);
      for (const child of allEntries) {
        await collectDroppedEntries(child, dirPath, dirs, files);
      }
    }
  }

  function hasFileDrag(event) {
    return Array.from(event.dataTransfer?.types || []).includes('Files');
  }

  function onFileDragEnter(event) {
    if (!hasFileDrag(event)) return;
    event.preventDefault();
    dragCounter += 1;
    draggingOver = true;
  }

  function onFileDragOver(event) {
    if (!hasFileDrag(event)) return;
    event.preventDefault();
    if (event.dataTransfer) event.dataTransfer.dropEffect = dragDropAllowed ? 'copy' : 'none';
  }

  function onFileDragLeave() {
    if (!draggingOver) return;
    dragCounter = Math.max(0, dragCounter - 1);
    if (dragCounter === 0) draggingOver = false;
  }

  async function handleDrop(e) {
    if (!hasFileDrag(e)) return;
    e.preventDefault();
    dragCounter = 0;
    draggingOver = false;
    if (!dragDropAllowed) return;
    const dtItems = e.dataTransfer?.items;
    if (!dtItems || dtItems.length === 0) {
      handleUploadFiles(e.dataTransfer?.files);
      return;
    }
    const entries = [];
    for (const item of dtItems) {
      const entry = item.webkitGetAsEntry?.();
      if (entry) entries.push(entry);
    }
    if (entries.some((en) => en.isDirectory)) {
      const dirs = [];
      const files = [];
      for (const en of entries) {
        await collectDroppedEntries(en, currentPath, dirs, files);
      }
      busy = true;
      for (const d of dirs) {
        try {
          if (publicShareToken) {
            await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/mkdir`, {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({ path: '', name: d }),
            });
          } else {
            await createFolder(user, auth, d);
          }
        } catch {}
      }
      busy = false;
      if (files.length > 0) {
        await queueUploadTargets(files);
      } else {
        await loadDirectory(currentPath);
      }
    } else {
      handleUploadFiles(e.dataTransfer?.files);
    }
  }

  async function queueUploadTargets(pairs) {
    if (!pairs || pairs.length === 0) return;
    clearTimeout(uploadResetTimer);
    if (!uploadingNow) {
      uploadQueue = [];
    }
    const newEntries = pairs.map((p) => {
      const id = uploadSeq++;
      pendingUploadFiles.push({ id, file: p.file, target: p.target });
      return { id, name: p.file.name, size: p.file.size || 0, loaded: 0, percent: 0, status: 'pending' };
    });
    uploadQueue = [...uploadQueue, ...newEntries];
    if (uploadingNow) return;
    uploadingNow = true;
    busy = true;
    uploadAbortController = new AbortController();
    const signal = uploadAbortController.signal;
    let succeeded = 0;
    let cancelled = false;
    try {
      while (pendingUploadFiles.length > 0 && !signal.aborted) {
        const job = pendingUploadFiles.shift();
        uploadQueue = uploadQueue.map((q) => (q.id === job.id ? { ...q, status: 'uploading' } : q));
        try {
          if (publicShareToken) {
            const res = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/upload?path=${encodeURIComponent(job.target)}`, {
              method: 'POST',
              body: job.file,
              signal,
            });
            if (!res.ok) throw new Error(await res.text().catch(() => '') || 'Upload failed');
          } else {
            await uploadFile(user, auth, job.target, job.file, (pct, loaded) => {
              uploadQueue = uploadQueue.map((q) => (q.id === job.id ? {
                ...q,
                percent: pct,
                loaded: typeof loaded === 'number' ? Math.min(q.size || loaded, loaded) : Math.round((pct / 100) * (q.size || 0)),
              } : q));
            }, signal);
          }
          uploadQueue = uploadQueue.map((q) => (q.id === job.id ? { ...q, loaded: q.size || 0, percent: 100, status: 'done' } : q));
          succeeded++;
        } catch (err) {
          if (err?.name === 'AbortError' || signal.aborted) {
            cancelled = true;
            break;
          }
          uploadQueue = uploadQueue.map((q) => (q.id === job.id ? { ...q, status: 'error' } : q));
          addToast(`Failed to upload ${job.file.name}: ${err.message}`, 'error');
        }
      }
      if (succeeded > 0 && !cancelled) {
        await loadDirectory(currentPath);
      }
    } finally {
      uploadingNow = false;
      busy = false;
      uploadAbortController = null;
      if (cancelled) {
        uploadQueue = [];
      } else {
        const hasErrors = uploadQueue.some((q) => q.status === 'error');
        uploadResetTimer = setTimeout(() => {
          if (!uploadingNow) uploadQueue = [];
        }, hasErrors ? 5000 : 2500);
      }
    }
  }

  async function handleUploadFiles(fileList) {
    if (section === 'trash') return;
    newMenuOpen = false;
    if (!fileList || fileList.length === 0) return;
    const pairs = Array.from(fileList).map((f) => ({
      file: f,
      target: currentPath ? `${currentPath}/${f.name}` : f.name,
    }));
    await queueUploadTargets(pairs);
  }

  function canDeleteItem(item) {
    if (!item || !canEditCurrent || isReadOnlyIncomingShare) return false;
    if (item.sharedBy && item.canDelete === false) return false;
    return true;
  }

  function scheduleDelete(itemsToDelete) {
    if (!canEditCurrent || !itemsToDelete || itemsToDelete.length === 0) return;
    const deletable = itemsToDelete.filter((i) => canDeleteItem(i));
    if (deletable.length === 0) {
      addToast('Read-only shared items cannot be deleted', 'error');
      return;
    }
    const skipped = itemsToDelete.length - deletable.length;
    if (skipped > 0) {
      addToast(`Skipped ${skipped} read-only shared ${skipped === 1 ? 'item' : 'items'}`, 'info');
    }
    const paths = new Set(deletable.map((i) => i.path));
    const snapshot = [...deletable];
    items = items.filter((i) => !paths.has(i.path));
    if (selectedItem && paths.has(selectedItem.path)) selectedItem = null;
    checkedPaths = new Set();
    lastCheckedPath = '';

    if (publicShareToken) {
      fetch(`/s/${encodeURIComponent(publicShareToken)}/api/delete`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ paths: snapshot.map((s) => s.path) }),
      })
        .then(async (res) => {
          if (!res.ok) throw new Error((await res.text().catch(() => '')) || `Delete failed: ${res.status}`);
          addToast(snapshot.length === 1 ? `Deleted "${snapshot[0].name}"` : `Deleted ${snapshot.length} items`, 'success');
        })
        .catch(async (err) => {
          addToast(err.message, 'error');
          await loadDirectory(currentPath);
        });
      return;
    }

    const label = snapshot.length === 1 ? `Moved "${snapshot[0].name}" to Trash` : `Moved ${snapshot.length} items to Trash`;
    let undone = false;
    const timer = setTimeout(async () => {
      if (undone) return;
      try {
        for (const it of snapshot) {
          await deleteItem(user, auth, it.path);
        }
      } catch (err) {
        addToast(err.message, 'error');
        await loadDirectory(currentPath);
      }
    }, 6000);

    addToast(label, 'info', 'Undo', () => {
      undone = true;
      clearTimeout(timer);
      const existing = new Set(items.map((i) => i.path));
      items = [...items, ...snapshot.filter((s) => !existing.has(s.path))];
      addToast('Restored', 'success');
    }, 6000);
  }

  function handleDelete(item) {
    if (!item) return;
    scheduleDelete([item]);
  }

  function trashTargets(items) {
    const source = Array.isArray(items) && items.length > 0
      ? items
      : checkedItems.length > 0
        ? checkedItems
        : selectedItem
          ? [selectedItem]
          : [];
    return source.filter((item) => item?.trashEntry);
  }

  async function performTrashOperation(targets, operation, successLabel) {
    if (busy || targets.length === 0) return;
    busy = true;
    let succeeded = 0;
    const failures = [];
    try {
      // The backend exposes single-entry MOVE/DELETE operations. Sequential
      // requests provide bulk behavior without assuming a bulk DAV extension.
      for (const item of targets) {
        try {
          await operation(item);
          succeeded++;
        } catch (err) {
          failures.push({ item, error: err });
        }
      }
      if (succeeded > 0) addToast(`${successLabel} ${succeeded} item(s)`, 'success');
      if (failures.length > 0) {
        const first = failures[0];
        addToast(`${failures.length} operation(s) failed. ${first.item.name}: ${first.error.message}`, 'error', '', null, 6500);
      }
    } finally {
      if (section === 'trash') {
        checkedPaths = new Set();
        selectedItem = null;
        await loadTrash();
      }
      busy = false;
    }
  }

  function restoreTrashItems(items) {
    const targets = trashTargets(items);
    if (targets.length === 0) return;
    performTrashOperation(targets, (item) => restoreTrashItem(user, auth, item), 'Restored');
  }

  function requestTrashPermanentDelete(items) {
    const targets = trashTargets(items);
    if (targets.length === 0) return;
    const single = targets.length === 1 ? targets[0] : null;
    trashConfirm = {
      kind: 'permanent',
      items: targets,
      title: single ? 'Permanently delete this entry?' : `Permanently delete ${targets.length} entries?`,
      message: single
        ? `“${single.name}” will be permanently deleted. This cannot be undone.`
        : `The ${targets.length} selected Trash entries will be permanently deleted. This cannot be undone.`,
      confirmLabel: 'Permanent delete',
    };
  }

  function requestEmptyTrash() {
    if (trashItems.length === 0 || busy) return;
    trashConfirm = {
      kind: 'empty',
      items: [],
      title: 'Empty Trash?',
      message: `All ${trashItems.length} item(s) in Trash will be permanently deleted. This cannot be undone. Cancel leaves Trash unchanged.`,
      confirmLabel: 'Empty trash',
    };
  }

  async function confirmTrashAction() {
    const request = trashConfirm;
    if (!request || busy) return;
    trashConfirm = null;
    if (request.kind === 'permanent') {
      await performTrashOperation(request.items, (item) => deleteTrashItem(user, auth, item), 'Permanently deleted');
      return;
    }
    if (request.kind === 'empty') {
      busy = true;
      try {
        await emptyTrash(user, auth);
        addToast('Trash emptied', 'success');
      } catch (err) {
        addToast(err.message, 'error');
      } finally {
        if (section === 'trash') {
          checkedPaths = new Set();
          selectedItem = null;
          await loadTrash();
        }
        busy = false;
      }
    }
  }

  async function renameCurrentFolder(crumb, newName) {
    const oldPath = crumb?.path;
    const trimmed = newName.trim();
    if (!oldPath || oldPath !== currentPath || !trimmed || trimmed === crumb.name) return;
    const parent = oldPath.includes('/') ? oldPath.slice(0, oldPath.lastIndexOf('/')) : '';
    const toPath = parent ? `${parent}/${trimmed}` : trimmed;
    try {
      if (publicShareToken) {
        const res = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/rename`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ path: oldPath, newName: trimmed }),
        });
        if (!res.ok) throw new Error((await res.text().catch(() => '')) || 'Failed to rename');
      } else {
        await moveItem(user, auth, oldPath, toPath);
      }
      addToast(`Renamed to "${trimmed}"`, 'success');
      await loadDirectory(toPath);
    } catch (err) {
      addToast(err.message, 'error');
    }
  }

  async function handleRename(item, newName) {
    if (publicShareToken) {
      busy = true;
      try {
        const res = await fetch(`/s/${encodeURIComponent(publicShareToken)}/api/rename`, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ path: item.path, newName }),
        });
        if (!res.ok) throw new Error(await res.text().catch(() => '') || 'Failed to rename');
        addToast(`Renamed to "${newName}"`, 'success');
        await loadDirectory(currentPath, null, true);
        const parent = item.path.includes('/') ? item.path.slice(0, item.path.lastIndexOf('/')) : '';
        const toPath = parent ? `${parent}/${newName}` : newName;
        const renamed = items.find((i) => i.path === toPath || i.name === newName);
        if (renamed) {
          selectItem(renamed);
          await tick();
          document.querySelector(`[data-path="${CSS.escape(renamed.path)}"]`)?.scrollIntoView({ block: 'nearest' });
        }
      } catch (err) {
        addToast(err.message, 'error');
      } finally {
        busy = false;
      }
      return;
    }
    const parent = item.path.includes('/') ? item.path.slice(0, item.path.lastIndexOf('/')) : '';
    const toPath = parent ? `${parent}/${newName}` : newName;
    const oldName = item.name;
    const oldPath = item.path;
    const wasChecked = checkedPaths.has(oldPath);
    if (wasChecked) {
      checkedPaths = new Set([...checkedPaths].map((path) => path === oldPath ? toPath : path));
      if (lastCheckedPath === oldPath) lastCheckedPath = toPath;
    }
    // Optimistic UI update for instant feedback
    item.name = newName;
    item.path = toPath;
    items = [...items];
    selectItem(item);
    try {
      await moveItem(user, auth, oldPath, toPath);
      addToast(`Renamed to "${newName}"`, 'success');
      await loadDirectory(currentPath, null, true);
      const renamed = items.find((i) => i.path === toPath);
      if (renamed) selectItem(renamed);
    } catch (err) {
      if (wasChecked) {
        checkedPaths = new Set([...checkedPaths].map((path) => path === toPath ? oldPath : path));
        if (lastCheckedPath === toPath) lastCheckedPath = oldPath;
      }
      item.name = oldName;
      item.path = oldPath;
      items = [...items];
      selectItem(item);
      addToast(err.message, 'error');
    }
  }

  function applyFavoriteStates(states) {
    const update = (list) => list.map((item) => states.has(item.path)
      ? { ...item, favorite: states.get(item.path) }
      : item);
    items = update(items);
    searchListItems = update(searchListItems);
    if (selectedItem && states.has(selectedItem.path)) {
      selectedItem = { ...selectedItem, favorite: states.get(selectedItem.path) };
    }
    if (currentFolderItem && states.has(currentFolderItem.path)) {
      currentFolderItem = { ...currentFolderItem, favorite: states.get(currentFolderItem.path) };
    }
  }

  async function handleBulkFavorite() {
    const targets = checkedItems;
    if (targets.length === 0) return;
    const favorite = !targets.every((item) => item.favorite);
    const previous = new Map(targets.map((item) => [item.path, item.favorite]));
    applyFavoriteStates(new Map(targets.map((item) => [item.path, favorite])));
    const results = await Promise.allSettled(
      targets.map((item) => toggleFavorite(user, auth, item.path, favorite)),
    );
    const failed = targets.filter((_, index) => results[index].status === 'rejected');
    if (failed.length > 0) {
      applyFavoriteStates(new Map(failed.map((item) => [item.path, previous.get(item.path)])));
      const error = results.find((result) => result.status === 'rejected')?.reason;
      addToast(error?.message || `Failed to update ${failed.length} item(s)`, 'error');
    } else {
      addToast(favorite ? 'Added to Favorites' : 'Removed from Favorites', 'info');
    }
  }

  async function handleToggleFav(item) {
    const prev = item.favorite;
    const next = !prev;
    // Optimistic UI update so starring feels instant
    item.favorite = next;
    items = [...items];
    if (selectedItem?.path === item.path) selectedItem = { ...item };
    if (currentFolderItem?.path === item.path) currentFolderItem = { ...item };
    try {
      await toggleFavorite(user, auth, item.path, next);
      addToast(next ? 'Added to Favorites' : 'Removed from Favorites', 'info');
    } catch (err) {
      item.favorite = prev;
      items = [...items];
      if (selectedItem?.path === item.path) selectedItem = { ...item };
      if (currentFolderItem?.path === item.path) currentFolderItem = { ...item };
      addToast(err.message, 'error');
    }
  }

  function addTag(item, tag) {
    const existing = tagsMap[item.path] || [];
    if (!existing.includes(tag)) {
      tagsMap = { ...tagsMap, [item.path]: [...existing, tag] };
      addServerTag(auth, item.path, tag).catch(() => {});
    }
  }

  function removeTag(item, tag) {
    const existing = tagsMap[item.path] || [];
    tagsMap = { ...tagsMap, [item.path]: existing.filter((t) => t !== tag) };
    removeServerTag(auth, item.path, tag).catch(() => {});
  }

  async function openDetailsModal(item) {
    if (!item) return;
    detailsModalItem = item;
    detailsModalOpen = true;
    try {
      const [shares, act] = await Promise.all([
        listShares(auth, item.path),
        item.fileId ? fetchActivity(auth, item.fileId) : Promise.resolve([]),
      ]);
      if (detailsModalItem?.path === item.path) {
        targetShares = shares;
        itemActivity = act;
      }
    } catch {}
  }

  function syncCurrentFolderShares(item, shares) {
    if (!item?.path) return;
    const norm = (p) => String(p || '').replace(/^\/+|\/+$/g, '');
    const targetPath = norm(item.path);
    const hasShareLink = shares.some((share) => share.share_type === 3 || share.token);
    const sharedWith = shares
      .filter((share) => !share.token && share.share_with)
      .map((share) => share.share_with_displayname || share.share_with);
    allShares = [
      ...allShares.filter((share) => norm(share.path) !== targetPath),
      ...shares,
    ];
    const patch = (entry) => (entry && norm(entry.path) === targetPath) ? { ...entry, hasShareLink, sharedWith } : entry;
    items = items.map(patch);
    searchListItems = searchListItems.map(patch);
    recentFiles = recentFiles.map(patch);
    if (selectedItem && norm(selectedItem.path) === targetPath) selectedItem = patch(selectedItem);
    if (currentFolderItem && norm(currentFolderItem.path) === targetPath) currentFolderItem = patch(currentFolderItem);
  }

  async function openShareModal(item) {
    if (!item) return;
    const topSeg = (item.path || '').replace(/^\/+|\/+$/g, '').split('/')[0];
    const incoming = sharedWithMeList.find((s) => (s.file_target || s.path || '').replace(/^\/+|\/+$/g, '') === topSeg);
    const resolvedItem = (!item.sharedBy && incoming)
      ? { ...item, sharedBy: incoming.uid_file_owner || incoming.uid_owner || '' }
      : item;
    shareModalItem = resolvedItem;
    shareModalOpen = true;
    shareLoading = true;
    try {
      if (resolvedItem.sharedBy && resolvedItem.sharedBy !== user) {
        targetShares = incoming ? [incoming] : [];
      } else {
        targetShares = await listShares(auth, resolvedItem.path).catch(() => []);
        syncCurrentFolderShares(resolvedItem, targetShares);
      }
    } finally {
      shareLoading = false;
    }
  }

  let shareError = $state('');

  async function handleCreateShare(options = {}) {
    const target = shareModalItem || selectedItem;
    if (!target) return;
    shareLoading = true;
    shareError = '';
    try {
      await createPublicShare(auth, target.path, options);
      targetShares = await listShares(auth, target.path);
      syncCurrentFolderShares(target, targetShares);
      if (!shareModalOpen) {
        addToast(options.shareWith ? `Shared with ${options.shareWith}` : 'Public share link created', 'success');
      }
    } catch (err) {
      if (shareModalOpen) shareError = err.message || 'Failed to update sharing settings';
      else addToast(err.message, 'error');
    } finally {
      shareLoading = false;
    }
  }

  async function handleDeleteShare(id) {
    shareLoading = true;
    shareError = '';
    try {
      await deleteShare(auth, id);
      const target = shareModalItem || selectedItem;
      if (target) {
        targetShares = await listShares(auth, target.path);
        syncCurrentFolderShares(target, targetShares);
      }
      if (section === 'shares') allShares = await listShares(auth);
      if (!shareModalOpen) addToast('Share link deleted', 'info');
    } catch (err) {
      if (shareModalOpen) shareError = err.message || 'Failed to remove access';
      else addToast(err.message, 'error');
    } finally {
      shareLoading = false;
    }
  }

  function copyLink(share) {
    const url = share.url || `${window.location.origin}/s/${share.token}`;
    navigator.clipboard.writeText(url);
    copiedId = share.id;
    addToast('Share link copied to clipboard', 'success');
    setTimeout(() => (copiedId = null), 1800);
  }

  async function refreshVersionsAfterChange(item) {
    if (!item) return;
    const itemPath = item.path;
    const fileId = item.fileId;
    const activityRequest = fileId ? fetchActivity(auth, fileId) : Promise.resolve([]);
    const updateActivity = (activity) => {
      if (selectedItem?.path === itemPath && selectedItem?.fileId === fileId) itemActivity = activity;
    };
    if (section === 'files') {
      await loadDirectory(currentPath, null, true, { updateUrl: false });
      const refreshed = items.find((entry) => entry.path === item.path) || item;
      const [, activity] = await Promise.all([loadFileVersions(refreshed), activityRequest]);
      updateActivity(activity);
    } else {
      const [, activity] = await Promise.all([loadFileVersions(item), activityRequest]);
      updateActivity(activity);
    }
  }

  async function restoreVersion(version) {
    const item = selectedItem;
    if (!item || version.isCurrent || versionRestoreLoading) return;
    versionRestoreLoading = true;
    try {
      await restoreVersionRequest(auth, user, item.fileId, version.timestamp, item.name);
      addToast('Version restored', 'success');
      if (selectedItem?.path === item.path) await refreshVersionsAfterChange(item);
    } catch (err) {
      addToast(err.message || 'Failed to restore version', 'error');
    } finally {
      versionRestoreLoading = false;
    }
  }

  function requestVersionDelete(version) {
    if (!version || version.isCurrent) return;
    versionDeleteTarget = version;
  }

  async function confirmVersionDelete() {
    const target = versionDeleteTarget;
    if (!target) return;
    versionDeleteLoading = true;
    try {
      await deleteVersion(target);
      versionDeleteTarget = null;
    } finally {
      versionDeleteLoading = false;
    }
  }

  async function deleteVersion(version) {
    const item = selectedItem;
    if (!item || version.isCurrent) return;
    try {
      await deleteVersionRequest(auth, user, item.fileId, version.timestamp);
      addToast('Version deleted', 'success');
      if (selectedItem?.path === item.path) await refreshVersionsAfterChange(item);
    } catch (err) {
      addToast(err.message || 'Failed to delete version', 'error');
    }
  }

  async function downloadVersion(version) {
    const item = selectedItem;
    if (!item) return;
    try {
      await downloadVersionRequest(auth, user, item.fileId, version.timestamp, item.name);
    } catch (err) {
      addToast(err.message || 'Failed to download version', 'error');
    }
  }

  let searchTimer;
  let searchSequence = 0;
  let searchError = $state('');
  function openSearchDialog() {
    searchOpen = true;
    if (searchQuery.trim()) onSearchInput();
  }

  function onSearchInput() {
    clearTimeout(searchTimer);
    const q = searchQuery.trim();
    const sequence = ++searchSequence;
    searchError = '';
    if (!q) {
      searching = false;
      searchResults = [];
      return;
    }
    // Start the indicator immediately during debounce, not after the request.
    searching = true;
    searchResults = [];
    searchTimer = setTimeout(async () => {
      try {
        const results = await searchFiles(auth, q);
        if (sequence !== searchSequence || searchQuery.trim() !== q) return;
        searchResults = results;
      } catch {
        if (sequence === searchSequence && searchQuery.trim() === q) {
          searchResults = [];
          searchError = 'Search failed. Try again.';
        }
      } finally {
        if (sequence === searchSequence && searchQuery.trim() === q) searching = false;
      }
    }, 200);
  }

  function searchResultDate(res) {
    const value = res.mtime ?? res.lastModified;
    if (value == null) return null;
    if (value instanceof Date) return value;
    if (typeof value === 'number') {
      const milliseconds = Math.abs(value) >= 1_000_000_000_000 ? value : value * 1000;
      return new Date(milliseconds);
    }
    const date = new Date(value);
    return Number.isNaN(date.getTime()) ? null : date;
  }

  function mapSearchResult(res) {
    const cleaned = (res.resourceUrl || '').replace(/^\/remote\.php\/dav\/files\/[^/]+\//, '');
    let p = cleaned;
    try { p = decodeURIComponent(cleaned); } catch {}
    p = p.replace(/^\/+|\/+$/g, '');
    return {
      name: res.title || p.split('/').pop() || p,
      path: p,
      isDir: res.resourceType === 'collection',
      size: res.size ?? 0,
      lastModified: searchResultDate(res),
      contentType: res.mime || res.contentType || '',
      fileId: res.fileId || res.fileid || '',
      favorite: false,
    };
  }

  const searchDialogItems = $derived(
    searchResults.map((res) => ({
      ...res,
      ...(res.resourceUrl ? mapSearchResult(res) : res),
    })),
  );

  function loadSearchMoreIfNeeded() {
    const el = scrollContainerEl;
    if (section !== 'search' || searchOpen || previewIndex >= 0 || searchListError || !el) return;
    if (el.scrollTop + el.clientHeight >= el.scrollHeight - 240) {
      loadSearchResultsPage();
    }
  }

  async function loadSearchResultsPage({ reset = false, query = searchQuery.trim(), sort = sortBy, direction = sortDir, type = typeFilter, allowInPreview = false } = {}) {
    if (reset && !query) {
      searchListSequence += 1;
      searchListItems = searchResults.map((result) => result.resourceUrl ? mapSearchResult(result) : result);
      searchListCursor = 0;
      searchListTotal = null;
      searchListFileTotal = null;
      searchListHasMore = false;
      searchListLoading = false;
      searchListLoadingMore = false;
      searchListError = '';
      searchListMime = '';
      loading = false;
      return;
    }
    if (!query) return;

    if (reset) {
      const sequence = ++searchListSequence;
      searchListRequestKey = JSON.stringify([query, sort, direction, type]);
      searchListQuery = query;
      searchListSort = sort;
      searchListDirection = direction;
      searchListMime = fileTypeMime(type);
      searchListItems = [];
      searchListCursor = 0;
      searchListTotal = null;
      searchListFileTotal = null;
      searchListHasMore = false;
      searchListLoading = true;
      searchListLoadingMore = false;
      searchListError = '';
      loading = true;
      try {
        const page = await searchFilesPage(auth, query, {
          limit: SEARCH_PAGE_SIZE,
          cursor: 0,
          sort,
          direction,
          mime: searchListMime,
        });
        if (sequence !== searchListSequence) return;
        searchListItems = page.entries.map(mapSearchResult);
        searchListCursor = page.cursor;
        if (page.total != null) searchListTotal = page.total;
        if (page.fileTotal != null) searchListFileTotal = page.fileTotal;
        searchListHasMore = page.isPaginated && page.cursor != null && page.entries.length > 0;
      } catch (err) {
        if (sequence === searchListSequence) searchListError = err.message || 'Search failed. Try again.';
      } finally {
        if (sequence === searchListSequence) {
          searchListLoading = false;
          loading = false;
          // A sort/filter change can leave the scroller at its old bottom position.
          // Re-check after the first page instead of dropping that scroll event.
          tick().then(() => {
            if (sequence === searchListSequence && section === 'search') loadSearchMoreIfNeeded();
          });
        }
      }
      return;
    }

    if (previewIndex >= 0 && !allowInPreview) return;
    if (searchListLoading || searchListLoadingMore || !searchListHasMore) return;
    const sequence = searchListSequence;
    const requestKey = searchListRequestKey;
    const cursor = searchListCursor;
    const requestQuery = searchListQuery;
    const requestSort = searchListSort;
    const requestDirection = searchListDirection;
    const requestMime = searchListMime;
    searchListLoadingMore = true;
    searchListError = '';
    try {
      const page = await searchFilesPage(auth, requestQuery, {
        limit: SEARCH_PAGE_SIZE,
        cursor,
        sort: requestSort,
        direction: requestDirection,
        mime: requestMime,
      });
      if (sequence !== searchListSequence || requestKey !== searchListRequestKey) return;
      searchListItems = [...searchListItems, ...page.entries.map(mapSearchResult)];
      searchListCursor = page.cursor;
      if (page.total != null) searchListTotal = page.total;
      if (page.fileTotal != null) searchListFileTotal = page.fileTotal;
      searchListHasMore = page.isPaginated && page.cursor != null && page.entries.length > 0;
    } catch (err) {
      if (sequence === searchListSequence && requestKey === searchListRequestKey) {
        searchListError = err.message || 'Failed to load more results.';
      }
    } finally {
      if (sequence === searchListSequence) {
        searchListLoadingMore = false;
      }
    }
  }

  function openSearchResultsList() {
    if (previewIndex >= 0) closeImagePreview(false);
    searchOpen = false;
    section = 'search';
    selectedItem = null;
    checkedPaths = new Set();
    lastCheckedPath = '';
    syncUrl('search', '', {}, null, searchQuery.trim());
  }

  function handleSearchPageKeydown(event) {
    event.stopPropagation();
    if (event.key !== 'Enter') return;
    event.preventDefault();
    event.currentTarget.blur();
    tick().then(() => {
      const firstRow = scrollContainerEl?.querySelector('[data-path]');
      if (firstRow instanceof HTMLElement) {
        firstRow.focus({ preventScroll: true });
        const item = displayedItems.find((entry) => entry.path === firstRow.dataset.path);
        if (item) selectItem(item);
      } else {
        scrollContainerEl?.focus({ preventScroll: true });
      }
    });
  }

  $effect(() => {
    if (section !== 'search') {
      searchListSequence += 1;
      searchListLoading = false;
      searchListLoadingMore = false;
      searchListRequestKey = '';
      return;
    }
    if (searchOpen) {
      searchListRequestKey = '';
      return;
    }
    const query = searchQuery.trim();
    const sort = sortBy;
    const direction = sortDir;
    const type = typeFilter;
    const key = JSON.stringify([query, sort, direction, type]);
    if (key === searchListRequestKey) return;
    searchListRequestKey = key;
    untrack(() => loadSearchResultsPage({ reset: true, query, sort, direction, type }));
  });

  $effect(() => {
    if (!routeReady || (!auth && !publicShareToken) || previewIndex >= 0) return;
    if (section === 'files') {
      syncUrl('files', currentPath, {}, null, '', true);
    } else if (section === 'search' && !searchOpen) {
      syncUrl('search', '', {}, null, searchQuery.trim(), true);
    }
  });

  function isImage(item) {
    return item.contentType?.startsWith('image/') || /\.(png|jpe?g|gif|webp|bmp|svg|tiff?|avif|heic|heif|ico)$/i.test(item.name);
  }

  function isVideo(item) {
    if (!item || item.isDir) return false;
    const extension = item.name?.includes('.') ? item.name.split('.').pop().toLowerCase() : '';
    return item.contentType?.startsWith('video/') || VIDEO_EXTENSIONS.has(extension);
  }

  function fileUrl(item) {
    if (publicShareToken) {
      const p = item?.path ?? '';
      return p
        ? `/s/${encodeURIComponent(publicShareToken)}/download?path=${encodeURIComponent(p)}`
        : `/s/${encodeURIComponent(publicShareToken)}/download`;
    }
    const clean = item.path.split('/').map(encodeURIComponent).join('/');
    return `/remote.php/dav/files/${encodeURIComponent(user)}/${clean}`;
  }

  let recentItems = $derived([...recentFiles]);

  async function loadRecentFiles() {
    if (!auth || !user || recentRequestActive) return;
    const request = ++recentRequest;
    const requestUser = user;
    const requestAuth = auth;
    recentRequestActive = true;
    recentLoading = true;
    try {
      const recent = await fetchRecentFiles(requestAuth, 60);
      if (request !== recentRequest || requestUser !== user || requestAuth !== auth) return;
      if (recentClientUpdated) {
        const paths = new Set(recentFiles.map((entry) => entry.path));
        recentFiles = [
          ...recentFiles,
          ...recent.filter((entry) => !paths.has(entry.path)),
        ].slice(0, 60);
      } else {
        recentFiles = recent;
      }
      if (section === 'recent') items = recentFiles;
    } catch {} finally {
      if (request === recentRequest) {
        recentRequestActive = false;
        recentLoaded = true;
        recentLoading = false;
      }
    }
  }

  $effect(() => {
    const owner = auth && user ? `${user}:${auth}` : '';
    if (recentOwner !== owner) {
      recentOwner = owner;
      recentRequest += 1;
      recentRequestActive = false;
      recentLoaded = false;
      recentLoading = true;
      recentClientUpdated = false;
      recentFiles = [];
    }
    if (owner && !recentLoaded) loadRecentFiles();
  });

  let displayedItems = $derived.by(() => {
    let list = section === 'trash' ? trashItems : section === 'search' ? searchListItems : items;
    if (section === 'favorites') list = list.filter((i) => i.favorite);
    else if (section === 'tags') {
      list = selectedTag
        ? list.filter((i) => (tagsMap[i.path] || []).includes(selectedTag))
        : list.filter((i) => (tagsMap[i.path] || []).length > 0);
    }

    // Search results are already filtered by MIME on the server. Other
    // sections still use their loaded WebDAV metadata for local filtering.
    if (section !== 'search' && typeFilter !== 'all') list = list.filter((i) => fileTypeMatches(i, typeFilter));

    // Search pages arrive in the server's requested order. Sorting only the
    // loaded subset here would break the global order across pages.
    if (section === 'search') return list;
    return sortItems(list, sortBy, sortDir, section === 'trash');
  });

  let displayedPathSet = $derived.by(() => new Set(displayedItems.map((item) => item.path)));
  let folderItems = $derived(displayedItems.filter((i) => i.isDir));
  let fileItems = $derived(displayedItems.filter((i) => !i.isDir));
  let previewItems = $derived(displayedItems.filter((i) => !i.isDir));
  let checkedItems = $derived(displayedItems.filter((i) => checkedPaths.has(i.path)));
  let selectionMenuItems = $derived.by(() => {
    if (section === 'trash') {
      return [{
        label: 'Permanent delete',
        icon: Trash2,
        danger: true,
        onSelect: () => requestTrashPermanentDelete(checkedItems),
      }];
    }

    const hasSelection = checkedPaths.size > 0;
    const targets = hasSelection ? checkedItems : selectedItem ? [selectedItem] : [];
    const allFavorite = targets.length > 0 && targets.every((item) => item.favorite);
    const menuItems = [
      {
        label: hasSelection ? 'Deselect' : 'Select',
        icon: hasSelection ? CheckSquare : Square,
        onSelect: () => {
          if (hasSelection) {
            checkedPaths = new Set();
            selectedItem = null;
          } else if (selectedItem) {
            const index = displayedItems.findIndex((item) => item.path === selectedItem.path);
            toggleCheck(selectedItem.path, index >= 0 ? index : 0, false);
          }
        },
      },
      ...(!publicShareToken ? [
        { separator: true },
        {
          label: allFavorite ? 'Remove favorite' : 'Add to favorites',
          icon: Star,
          onSelect: () => {
            if (hasSelection) handleBulkFavorite();
            else if (selectedItem) handleToggleFav(selectedItem);
          },
        },
      ] : []),
    ];

    if (targets.some((item) => !item.isDir)) {
      menuItems.push({
        label: 'Download',
        icon: Download,
        onSelect: () => {
          if (hasSelection) downloadSelectedItems();
          else if (selectedItem && !selectedItem.isDir) downloadItem(selectedItem);
        },
      });
    }

    if (canEditCurrent) {
      menuItems.push(
        { separator: true },
        {
          label: 'Add to buffer',
          icon: ClipboardList,
          disabled: isReadOnlyIncomingShare,
          onSelect: (origin) => {
            const paths = hasSelection ? [...checkedPaths] : selectedItem ? [selectedItem.path] : [];
            cutItems(paths, hasSelection || selMenuFromPanel, selMenuFromPanel ? null : origin);
          },
        },
        { separator: true },
        {
          label: 'Delete',
          icon: Trash2,
          danger: true,
          disabled: isReadOnlyIncomingShare,
          onSelect: () => {
            if (hasSelection) handleBulkDelete();
            else if (selectedItem) handleDelete(selectedItem);
          },
        },
      );
    }
    return menuItems;
  });

  async function downloadItem(item) {
    if (!item) return;
    try {
      const blobUrl = await fetchPreviewBlob(auth, fileUrl(item));
      if (!blobUrl) {
        addToast('Download failed', 'error');
        return;
      }
      const link = document.createElement('a');
      link.href = blobUrl;
      link.download = item.name;
      document.body.appendChild(link);
      link.click();
      link.remove();
      setTimeout(() => URL.revokeObjectURL(blobUrl), 1000);
    } catch {
      addToast('Download failed', 'error');
    }
  }

  async function downloadSelectedItems() {
    if (checkedItems.length === 0) return;
    if (checkedItems.length === 1 && !checkedItems[0].isDir) {
      const f = checkedItems[0];
      const a = document.createElement('a');
      a.href = fileUrl(f);
      a.download = f.name;
      document.body.appendChild(a);
      a.click();
      a.remove();
      return;
    }
    if (publicShareToken) {
      const a = document.createElement('a');
      if (checkedItems.length === 1) {
        const f = checkedItems[0];
        a.href = `/s/${encodeURIComponent(publicShareToken)}/download?path=${encodeURIComponent(f.path)}`;
        a.download = f.isDir ? `${f.name}.zip` : f.name;
      } else {
        const pathsJson = JSON.stringify(checkedItems.map((i) => i.path));
        a.href = `/s/${encodeURIComponent(publicShareToken)}/api/zip?paths=${encodeURIComponent(pathsJson)}`;
        a.download = 'download.zip';
      }
      document.body.appendChild(a);
      a.click();
      a.remove();
      return;
    }
    busy = true;
    try {
      await downloadZip(auth, checkedItems.map((i) => i.path));
      addToast('ZIP archive downloaded', 'success');
    } catch (err) {
      addToast(err.message, 'error');
    } finally {
      busy = false;
    }
  }

  let breadcrumbs = $derived(() => {
    if (!currentPath) return [];
    const parts = currentPath.split('/');
    return parts.map((name, idx) => ({ name, path: parts.slice(0, idx + 1).join('/') }));
  });

  const sectionTitle = $derived(
    section === 'shared_others' || section === 'shares'
      ? 'Shared with others'
      : section === 'shared_me'
        ? 'Shared with me'
        : section === 'activity'
        ? 'Activity'
        : section === 'trash'
          ? 'Trash'
          : section === 'recent'
            ? 'Recent'
            : section === 'favorites'
              ? 'Favorites'
              : section === 'tags'
                ? 'Tags'
                : section === 'search'
                  ? 'Search results'
                  : 'All files'
  );

  $effect(() => {
    let title = 'Rustcloud';
    if (auth && user) {
      if (previewIndex >= 0 && selectedItem) title = selectedItem.name;
      else if (section === 'files' && currentPath) title = currentPath.split('/').pop();
      else if (section === 'tags' && selectedTag) title = `#${selectedTag}`;
      else title = sectionTitle;
      document.title = `${title} — Rustcloud`;
    } else {
      document.title = 'Rustcloud';
    }
  });

  const trashMode = $derived(section === 'trash');
  const sortOptions = $derived(trashMode
    ? [['name', 'Name'], ['originalPath', 'Original path'], ['date', 'Deleted'], ['size', 'Size']]
    : [['name', 'Name'], ['date', 'Modified'], ['size', 'Size']]);
  const sortLabel = $derived(sortBy === 'name'
    ? 'Name'
    : sortBy === 'originalPath' && trashMode
      ? 'Original path'
      : sortBy === 'date'
        ? trashMode ? 'Deleted' : 'Modified'
        : 'Size');
  const typeFilterLabel = $derived(FILE_TYPE_FILTERS.find((filter) => filter.id === typeFilter)?.label || 'All types');
</script>

{#snippet commandPanel()}
        <!-- Header command panel: breadcrumbs + actions -->
        <div class="h-[46px] px-0 flex items-center justify-between gap-2 w-full min-w-0">
              <div class="flex items-center gap-0.5 min-w-0 overflow-hidden flex-1 pl-2.5">
                {#if section === 'files'}
                  <Breadcrumbs
                    rootLabel={publicShareToken ? (publicShareInfo?.name || 'Shared') : sectionTitle}
                    items={breadcrumbs()}
                    currentItem={currentFolderItem}
                    onNavigate={navigateFromBreadcrumb}
                    onRename={isReadOnlyIncomingShare || !canEditCurrent ? null : renameCurrentFolder}
                    onToggleFavorite={handleToggleFav}
                    onShare={openShareModal}
                  />
                {:else if section === 'search'}
                  <div class="relative flex-1 min-w-0 w-full">
                    <Search size={14} class="absolute left-2.5 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)] pointer-events-none" />
                    <input
                      type="text"
                      bind:value={searchQuery}
                      placeholder="Search files and folders..."
                      aria-label="Search results"
                      data-testid="search-page-input"
                      onkeydown={handleSearchPageKeydown}
                      class="w-full h-[30px] pl-8 pr-3 rounded-md bg-transparent border border-[var(--border-color)] text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] outline-none hover:bg-[var(--bg-surface)] hover:border-[var(--border-color)] focus:bg-[var(--bg-surface)] focus:border-[var(--accent)] select-text"
                    />
                  </div>
                {:else if section === 'tags' && selectedTag}
                  <button
                    type="button"
                    onclick={() => { focusedTag = selectedTag; selectedTag = ''; selectedItem = null; checkedPaths = new Set(); }}
                    data-testid="breadcrumb-tags-root"
                    class="rc-ctrl-hover rc-breadcrumb text-[14.5px] px-0 py-1.5 rounded-[6px] cursor-pointer whitespace-nowrap shrink-0 text-[var(--text-tertiary)] font-medium"
                  >
                    {sectionTitle}
                  </button>
                  <ChevronRight size={14} class="text-[var(--text-tertiary)]/50 shrink-0" />
                  <span class="text-[14.5px] px-1.5 py-1 font-semibold truncate">#{selectedTag}</span>
                {:else}
                  <span class="text-[14.5px] px-0 py-1.5 whitespace-nowrap {(breadcrumbs().length === 0 && !selectedTag) ? 'font-semibold text-[var(--text-primary)]' : 'text-[var(--text-tertiary)] font-medium'}">
                    {sectionTitle}
                  </span>
                {/if}
              </div>

              {#if section !== 'activity' && !(section === 'tags' && !selectedTag)}
                <div class="flex items-center gap-2 shrink-0">
                  {#if section !== 'trash' && previewIndex < 0 && canEditCurrent}
                    <div class="relative buffer-menu-wrap shrink-0">
                      <button
                        onclick={(e) => { e.stopPropagation(); bufferMenuOpen = !bufferMenuOpen; newMenuOpen = false; }}
                        title="Move buffer"
                        aria-label="Buffer"
                        aria-expanded={bufferMenuOpen}
                        aria-haspopup="menu"
                        data-testid="buffer-button"
                        class="h-[28px] inline-flex items-center justify-center rounded-md text-[12.5px] font-medium cursor-pointer bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)] border border-[var(--border-color)] {clipboardPaths.length > 0 ? 'gap-1.5 px-2.5' : 'w-[28px]'}"
                      >
                        {#if clipboardPaths.length > 0}
                          <span class="min-w-[18px] h-[18px] px-1 inline-flex items-center justify-center rounded-full bg-[var(--accent)] text-[var(--accent-on-solid)] text-[10px] font-semibold tabular-nums" data-testid="buffer-count">
                            {clipboardPaths.length}
                          </span>
                          <span>Buffer</span>
                        {:else}
                          <ClipboardList size={14} class="text-[var(--text-secondary)]" />
                        {/if}
                      </button>
                      {#if bufferMenuOpen}
                        <div onpointerdown={(e) => e.stopPropagation()} onclick={(e) => e.stopPropagation()} class="absolute right-0 top-[32px] w-[350px] max-w-[calc(100vw-24px)] bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1.5 z-50" data-testid="buffer-menu" role="menu">
                          <div class="flex items-center justify-between gap-2 px-1.5 pb-1.5">
                            <span class="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-tertiary)]">Buffer</span>
                            {#if clipboardPaths.length > 0}
                              <button
                                type="button"
                                onclick={(event) => { event.stopPropagation(); clearClipboard(); }}
                                class="inline-flex items-center gap-1 px-1.5 py-1 rounded-md text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] cursor-pointer"
                                aria-label="Clear buffer"
                              >
                                <X size={12} />
                                <span>Empty buffer</span>
                              </button>
                            {/if}
                          </div>
                          {#if clipboardPaths.length === 0}
                            <div class="px-2.5 py-4 text-center text-[12px] leading-5 text-[var(--text-secondary)]" data-testid="buffer-empty">
                              Your buffer is empty.<br />
                              <span class="text-[var(--text-tertiary)]">Add files or folders and they’ll be kept here.</span>
                            </div>
                          {:else}
                            <div class="relative">
                              <div class="max-h-[196px] overflow-y-auto pr-0.5 pb-1" data-testid="buffer-items">
                                {#each clipboardItems as entry (entry.path)}
                                  <div class="rc-buf-row rc-menu-item h-[32px] flex items-center justify-between gap-2 px-2 rounded-md text-[12.5px] text-[var(--text-primary)]" title={entry.path}>
                                    <div class="flex items-center gap-2 min-w-0">
                                      {#if !entry.isDir && isImage(entry) && previewCache[entry.path]}
                                        <img src={previewCache[entry.path]} alt="" class="w-4.5 h-4.5 rounded-[3px] object-cover shrink-0" />
                                      {:else}
                                        <FileTypeIcon item={entry} size={15} {isImage} />
                                      {/if}
                                      <span class="truncate">{entry.name}</span>
                                    </div>
                                    <button
                                      type="button"
                                      onclick={(e) => {
                                        e.stopPropagation();
                                        clipboardPaths = clipboardPaths.filter((p) => p !== entry.path);
                                        clipboardItems = clipboardItems.filter((i) => i.path !== entry.path);
                                      }}
                                      title="Remove from buffer"
                                      aria-label="Remove {entry.name} from buffer"
                                      class="rc-buf-remove p-0.5 rounded hover:bg-[var(--bg-active)] text-[var(--text-tertiary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0 transition-opacity"
                                    >
                                      <X size={13} />
                                    </button>
                                  </div>
                                {/each}
                              </div>
                            </div>
                            <div class="mt-1 pt-1 border-t border-[var(--border-subtle)]">
                              <button
                                type="button"
                                disabled={section !== 'files' || isReadOnlyIncomingShare}
                                title={isReadOnlyIncomingShare ? 'Read-only shared folder' : section === 'files' ? 'Move items to this folder' : 'Open a folder in All files to move items here'}
                                onclick={() => { if (section === 'files' && !isReadOnlyIncomingShare) { bufferMenuOpen = false; pasteItems(); } }}
                                class="rc-sel-btn-primary w-full h-[30px] justify-center inline-flex items-center gap-1.5 px-2.5 rounded-md text-[12px] font-medium {section === 'files' && !isReadOnlyIncomingShare ? 'cursor-pointer' : 'opacity-45 cursor-not-allowed pointer-events-none'}"
                              >
                                <ClipboardPaste size={13} />
                                <span>Move here</span>
                              </button>
                            </div>
                          {/if}
                        </div>
                      {/if}
                    </div>
                  {/if}
                  {#if section === 'files' && previewIndex < 0 && canEditCurrent}
                    <div class="relative new-btn-wrap shrink-0">
                      <button
                        disabled={isReadOnlyIncomingShare}
                        onclick={() => { if (!isReadOnlyIncomingShare) { newMenuOpen = !newMenuOpen; bufferMenuOpen = false; } }}
                        title={isReadOnlyIncomingShare ? 'Read-only shared folder' : 'Create or upload'}
                        data-testid="new-button"
                        class="h-[28px] inline-flex items-center gap-1.5 px-2.5 rounded-md text-[12.5px] font-medium bg-[var(--accent)] text-[var(--accent-on-solid)] {isReadOnlyIncomingShare ? 'opacity-45 cursor-not-allowed' : 'hover:bg-[var(--accent-hover)] cursor-pointer'}"
                      >
                        <Plus size={14} />
                        <span>New</span>
                        <ChevronDown size={12} class="opacity-80" />
                      </button>
                      {#if newMenuOpen}
                        <div class="absolute right-0 top-[32px] w-44 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5" data-testid="new-menu">
                          <button
                            onclick={handleCreateFolder}
                            class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
                          >
                            <FolderPlus size={14} class="text-[var(--text-secondary)]" />
                            <span>New folder</span>
                          </button>
                          <label class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer">
                            <Upload size={14} class="text-[var(--text-secondary)]" />
                            <span>Upload files</span>
                            <input type="file" multiple hidden onchange={(e) => handleUploadFiles(e.target.files)} />
                          </label>
                        </div>
                      {/if}
                    </div>
                  {/if}
                </div>
              {/if}
            </div>

{/snippet}

<svelte:window
  onpointerdowncapture={(e) => {
    const t = e.target;
    if (bufferMenuOpen && !t?.closest?.('[data-testid="buffer-menu"], [data-testid="buffer-button"]')) {
      bufferMenuOpen = false;
    }
    if (newMenuOpen && !t?.closest?.('[data-testid="new-menu"], [data-testid="new-button"]')) {
      newMenuOpen = false;
    }
    if (filterMenuOpen && !t?.closest?.('.filter-menu-wrap')) {
      filterMenuOpen = false;
    }
    if (sortMenuOpen && !t?.closest?.('.sort-menu-wrap')) {
      sortMenuOpen = false;
    }
  }}
  onkeydowncapture={(e) => {
    if (wsOffline) {
      e.preventDefault();
      e.stopPropagation();
    }
  }}
  onwheel={(e) => {
    if (wsOffline) {
      e.preventDefault();
      e.stopPropagation();
    }
  }}
  ondragover={(e) => {
    if (wsOffline) {
      e.preventDefault();
      e.stopPropagation();
    }
  }}
  ondrop={(e) => {
    if (wsOffline) {
      e.preventDefault();
      e.stopPropagation();
    }
  }}
/>

{#if !auth && !publicShareToken}
  <Login onLogin={handleLogin} onQrApproved={handleLogin} loading={loginLoading} error={loginError} />
{:else}
  {#if wsOffline}
    <!-- Full-screen interaction blocker above all modals, menus, and popups -->
    <div
      class="fixed inset-0 z-[9990] bg-black/10 backdrop-grayscale cursor-wait select-none"
      aria-hidden="true"
      onpointerdown={(e) => { e.preventDefault(); e.stopPropagation(); }}
      onclick={(e) => { e.preventDefault(); e.stopPropagation(); }}
      oncontextmenu={(e) => { e.preventDefault(); e.stopPropagation(); }}
      onwheel={(e) => { e.preventDefault(); e.stopPropagation(); }}
      ontouchmove={(e) => { e.preventDefault(); e.stopPropagation(); }}
      ondragover={(e) => { e.preventDefault(); e.stopPropagation(); }}
      ondrop={(e) => { e.preventDefault(); e.stopPropagation(); }}
    ></div>
    <div class="fixed top-3 left-1/2 -translate-x-1/2 z-[9999] max-w-[calc(100vw-24px)] px-3.5 sm:px-4 py-2 rounded-full bg-amber-500 text-white shadow-xl text-[11.5px] sm:text-[12.5px] font-semibold flex items-center gap-2 whitespace-nowrap select-none pointer-events-auto">
      <WifiOff size={14} class="shrink-0" />
      <span class="rc-text-shimmer sm:hidden">Reconnecting...</span>
      <span class="rc-text-shimmer hidden sm:inline">Connection lost — reconnecting...</span>
    </div>
  {/if}
  <div
    class="h-screen w-screen overflow-hidden flex flex-col bg-[var(--bg-app)] relative transition-[filter] duration-300 {wsOffline ? 'grayscale pointer-events-none select-none opacity-80' : ''}"
    role="application"
    onpointerdown={onMarqueeDown}
    onkeydowncapture={blockMainWindowKeys}
  >
    <div class="flex-1 min-h-0 w-full {publicShareToken && previewIndex >= 0 ? '' : 'max-w-[1312px] mx-auto border-x border-[var(--border-subtle)]/55'} flex overflow-hidden">
      {#if !publicShareToken}
      <div class="flex flex-col shrink-0 w-0 min-h-0 {sidebarExpanded ? 'md:w-[224px]' : 'md:w-[58px]'}">
        <SidebarHeader
          {sidebarExpanded}
          onToggleSidebar={() => (sidebarExpanded = !sidebarExpanded)}
          onGoHome={() => switchSection('files')}
        />
      <Sidebar
        {section}
        {user}
        {avatarVersion}
        {theme}
        expanded={sidebarExpanded}
        mobileOpen={mobileMenuOpen}
        {quotaUsed}
        {quotaAvailable}
        bind:userMenuOpen
        onSwitchSection={switchSection}
        onCloseMobile={() => (mobileMenuOpen = false)}
        onOpenSearch={openSearchDialog}
        onOpenSettings={() => {
          userMenuOpen = false;
          settingsOpen = true;
        }}
        onToggleTheme={() => {
          theme = theme === 'dark' ? 'light' : 'dark';
          userMenuOpen = false;
        }}
        onLogout={logout}
      />
      </div>
      {/if}

      <div class="flex-1 min-w-0 h-full flex flex-col bg-[var(--bg-surface)] overflow-hidden">
        <div class="px-4 shrink-0 {publicShareToken && previewIndex >= 0 ? 'hidden' : ''}">
          <Topbar
            commandPanel={commandPanel}
            bind:searchQuery
            {searchResults}
            {searching}
            {onSearchInput}
            onOpenSearchList={openSearchResultsList}
            onSelectSearchResult={async (res) => {
              const fromUrl = (res.resourceUrl || '').replace(/^\/remote\.php\/dav\/files\/[^/]+\//, '');
              const dir = fromUrl
                ? (fromUrl.includes('/') ? fromUrl.slice(0, fromUrl.lastIndexOf('/')) : '')
                : (res.subline || '').replace(/^\/+|\/+$/g, '');
              const targetName = res.title || '';
              const targetPath = targetName ? (dir ? `${dir}/${targetName}` : targetName) : fromUrl;
              const isDir = res.isDir || res.resourceType === 'collection';
              const folderPath = res.path || mapSearchResult(res).path || targetPath;
              if (previewIndex >= 0) closeImagePreview(false);
              section = 'files';
              searchOpen = false;
              if (document.activeElement instanceof HTMLElement) {
                document.activeElement.blur();
              }
              if (isDir) {
                addRecentItem({ path: folderPath, isDir: true });
                await loadDirectory(folderPath);
                return;
              }
              await loadDirectory(dir);
              const found = items.find((i) => i.path === targetPath || i.name === targetName);
              if (found) openFile(found);
            }}
            onOpenMobileMenu={() => (mobileMenuOpen = true)}
            onSwitchSection={switchSection}
            wide={inspectorOpen && section !== 'shares' && section !== 'activity'}
            onOpenSearch={openSearchDialog}
          />
        </div>
      <div class="flex-1 min-h-0 flex overflow-hidden">
      <main bind:this={mainEl} class="flex-1 min-w-0 w-full h-full flex flex-col bg-[var(--bg-surface)] overflow-hidden relative">
        <div class="files-central-panel flex-1 min-h-0 flex flex-col {previewIndex >= 0 ? 'preview-active' : ''}">

        <div class="z-20 bg-[var(--bg-surface)] select-none shrink-0 {previewIndex >= 0 ? 'hidden' : ''}">
            <!-- Row 2: filters, compact selection/move panels, flexible space, and view switch -->
            {#if section !== 'activity' && !(section === 'tags' && !selectedTag)}
              <div class="relative h-[44px] files-central-content flex items-center justify-between gap-2 min-w-0">
                {#if checkedPaths.size === 0}
                <div class="flex items-center gap-2 min-w-0 shrink-0 order-1">
                    <!-- Filter menu dropdown -->
                    <div class="relative flex items-center filter-menu-wrap">
                      <button
                        onclick={() => { filterMenuOpen = !filterMenuOpen; sortMenuOpen = false; }}
                        class="rc-ctrl-hover h-[26px] inline-flex items-center gap-1.5 pl-2.5 pr-2 rounded-md border text-[12px] font-medium cursor-pointer {typeFilter !== 'all'
                          ? 'bg-[var(--accent-soft)] border-[var(--accent)]/50 text-[var(--accent)]'
                          : 'bg-transparent border-[var(--border-color)] text-[var(--text-primary)]'}"
                      >
                        <span>{typeFilterLabel}</span>
                        <ChevronDown size={12} class={typeFilter !== 'all' ? 'text-[var(--accent)]' : 'text-[var(--text-secondary)]'} />
                      </button>
                      {#if filterMenuOpen}
                        <div class="absolute left-0 top-[32px] w-40 bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-40 flex flex-col gap-0.5 text-[12.5px]">
                          {#each FILE_TYPE_FILTERS as filter}
                            {@const FilterIcon = FILE_TYPE_ICONS[filter.id]}
                            <button
                              onclick={() => { typeFilter = filter.id; filterMenuOpen = false; }}
                              class="rc-menu-item flex items-center gap-2.5 px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer text-[var(--text-primary)]"
                            >
                              <FilterIcon size={14} strokeWidth={1.5} class="shrink-0 text-[var(--text-secondary)]" />
                              <span class="flex-1 text-left">{filter.label}</span>
                              {#if typeFilter === filter.id}<Check size={13} class="shrink-0 text-[var(--accent)]" />{/if}
                            </button>
                          {/each}
                        </div>
                      {/if}
                    </div>

                    <div class="hidden sm:block h-4 w-[1px] bg-[var(--border-color)]"></div>

                    <!-- Sort menu dropdown + direction toggle -->
                    <div class="flex items-center gap-1">
                      <div class="relative sort-menu-wrap">
                        <button
                          onclick={() => { sortMenuOpen = !sortMenuOpen; filterMenuOpen = false; }}
                          class="rc-ctrl-hover h-[26px] inline-flex items-center gap-1.5 pl-2.5 pr-2 rounded-md bg-transparent border border-[var(--border-color)] text-[12px] font-medium text-[var(--text-primary)] cursor-pointer"
                        >
                          <span>{sortLabel}</span>
                          <ChevronDown size={11} class="text-[var(--text-secondary)]" />
                        </button>
                        {#if sortMenuOpen}
                          <div class="absolute left-0 top-[32px] w-44 bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-40 flex flex-col gap-0.5 text-[12.5px]">
                            {#each sortOptions as [val, label]}
                              <button
                                onclick={() => { sortBy = val; sortMenuOpen = false; }}
                                class="rc-menu-item flex items-center justify-between px-2.5 py-1.5 rounded-md hover:bg-[var(--bg-active)] text-left cursor-pointer text-[var(--text-primary)]"
                              >
                                <span>{label}</span>
                                {#if sortBy === val}<Check size={13} class="text-[var(--accent)]" />{/if}
                              </button>
                            {/each}
                          </div>
                        {/if}
                      </div>
                      <button
                        onclick={() => (sortDir = sortDir === 'asc' ? 'desc' : 'asc')}
                        title={sortDir === 'asc' ? 'Ascending' : 'Descending'}
                        class="rc-ctrl-hover h-[26px] w-[26px] flex items-center justify-center rounded-md border border-[var(--border-color)] bg-transparent text-[var(--text-secondary)] cursor-pointer"
                      >
                        {#if sortDir === 'asc'}<ArrowUp size={13} />{:else}<ArrowDown size={13} />{/if}
                      </button>
                    </div>
                  </div>
                {/if}
                <SelectionPill
                  inline
                  count={checkedPaths.size}
                  {section}
                  {busy}
                  activeSingle={checkedPaths.size === 1 ? checkedItems[0] : null}
                  publicShare={Boolean(publicShareToken)}
                  canEdit={canEditCurrent}
                  editDisabled={isReadOnlyIncomingShare || (checkedItems.length > 0 && checkedItems.every((i) => !canDeleteItem(i)))}
                  onClear={() => { checkedPaths = new Set(); selectedItem = null; selMenuOpen = false; }}
                  onRestore={() => restoreTrashItems(checkedItems)}
                  onDownload={() => downloadSelectedItems()}
                  onCut={(e) => {
                    const r = e.currentTarget.getBoundingClientRect();
                    cutItems([...checkedPaths], { fromCounter: false, origin: { x: r.left + r.width / 2, y: r.top + r.height / 2 } });
                  }}
                  onShare={() => { if (checkedPaths.size === 1 && checkedItems[0]) openShareModal(checkedItems[0]); }}
                  onOpenMenu={openSelectionMenu}
                />
                <div class="flex-1 min-w-0 order-3" aria-hidden="true"></div>

                <div class="flex items-center gap-2 shrink-0 ml-auto order-4" data-testid="view-switch">
                  {#if section === 'trash' && checkedPaths.size === 0 && trashItems.length > 0}
                    <button
                      type="button"
                      onclick={requestEmptyTrash}
                      disabled={busy}
                      class="shrink-0 h-[26px] inline-flex items-center gap-1.5 px-2.5 rounded-md border border-[var(--danger)]/40 text-[var(--danger)] hover:bg-[var(--danger)]/10 text-[12px] font-medium cursor-pointer disabled:opacity-50"
                    >
                      <Trash2 size={13} />
                      <span>Empty trash</span>
                    </button>
                  {/if}
                  <div class="inline-flex items-center bg-[var(--bg-subtle)] rounded-md p-0.5 border border-[var(--border-color)]">
                    <button
                      onclick={() => (viewMode = 'list')}
                      title="List view"
                      class="h-[22px] w-[26px] flex items-center justify-center rounded-[4px] cursor-pointer {viewMode === 'list'
                        ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]'
                        : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-active)]'}"
                    >
                      <List size={13} />
                    </button>
                    <button
                      onclick={() => (viewMode = 'grid')}
                      title="Grid view"
                      class="h-[22px] w-[26px] flex items-center justify-center rounded-[4px] cursor-pointer {viewMode === 'grid'
                        ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-[0_1px_2px_rgba(0,0,0,0.06)]'
                        : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--bg-active)]'}"
                    >
                      <LayoutGrid size={13} />
                    </button>
                  </div>
                </div>

                {#if isBusy}
                  <div class="absolute bottom-[-1px] left-0 right-0 h-[2px] z-20 overflow-hidden pointer-events-none" role="progressbar" aria-label="Loading">
                    <div class="rc-shimmer h-full w-1/2"></div>
                  </div>
                {/if}
              </div>
            {/if}
        </div>

        <div
          class="relative flex-1 min-h-0 flex"
          role="region"
          aria-label="File list"
          ondragenter={onFileDragEnter}
          ondragover={onFileDragOver}
          ondragleave={onFileDragLeave}
          ondrop={handleDrop}
        >
        <div
          bind:this={scrollContainerEl}
          onscroll={onListScroll}
          tabindex="-1"
          class="rc-scroll-hover {isScrolling ? 'rc-scrolling' : ''} flex-1 min-h-0 {previewIndex >= 0 ? 'overflow-hidden p-0 bg-black' : 'overflow-y-auto'}"
        >
          {#if previewIndex >= 0}
            <Lightbox
              inline
              closable={!(publicShareToken && publicShareInfo?.itemType === 'file')}
              items={previewItems}
              totalItems={section === 'search' ? searchListFileTotal : previewItems.length}
              hasMore={section === 'search' && searchListHasMore}
              onLoadMore={() => loadSearchResultsPage({ allowInPreview: true })}
              currentIndex={previewIndex}
              {previewCache}
              {fullImageCache}
              {isImage}
              {isVideo}
              getFileUrl={fileUrl}
              onLoadFull={ensureFullImage}
              onLoadVideo={loadVideo}
              onDownload={downloadItem}
              onChangeIndex={(i) => {
                previewIndex = i;
                const item = previewItems[i];
                if (item) {
                  selectItem(item);
                  syncPreviewUrl(item);
                }
              }}
              onOpenFolder={openPreviewFolder}
              onClose={closeImagePreview}
            />
          {:else}
          {#if section === 'activity'}
            {#if !loading && activityList.length === 0}
              <div class="py-16 px-6 text-[13px] text-[var(--text-tertiary)]">No recent activity</div>
            {:else}
              <div class="w-full">
                {#each activityList as act}
                  <div class="flex items-center justify-between gap-4 py-2.5 px-4 border-b border-[var(--border-subtle)] hover:bg-[var(--bg-hover)] text-[13px]">
                    <div class="flex items-center gap-2.5 min-w-0">
                      <Activity size={14} class="text-[var(--text-tertiary)] shrink-0" />
                      <span class="truncate text-[var(--text-primary)]">{act.subject || act.message || 'File event'}</span>
                    </div>
                    <small class="text-[11.5px] text-[var(--text-secondary)] tabular-nums whitespace-nowrap shrink-0 hidden sm:inline">
                      {formatDate(act.datetime)}
                    </small>
                  </div>
                {/each}
              </div>
            {/if}
          {:else}
            {#if errorMsg}
              <div class="m-4 bg-red-500/10 text-[var(--danger)] border border-[var(--danger)]/30 px-3 py-2 rounded-md text-[12.5px]">{errorMsg}</div>
            {/if}

            {#if section === 'tags' && !selectedTag}
              {#if !loading && tagFolders.length === 0}
                <div class="h-full min-h-[300px] flex flex-col items-center justify-center gap-3 px-6 text-center select-none">
                  <Tag size={40} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">No tags yet</p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">Open any file or folder menu → Details to add tags.</p>
                  </div>
                </div>
              {:else}
                <div class="w-full" role="grid" aria-label="Tags list">
                  <div class="sticky top-0 z-10 h-[32px] px-4 bg-[var(--bg-surface)] border-b border-[var(--border-color)] flex items-center text-[11.5px] font-medium text-[var(--text-tertiary)]">
                    <div class="flex-1 min-w-0">
                      <button
                        type="button"
                        onclick={() => toggleTagSort('name')}
                        data-testid="tag-sort-name"
                        class="inline-flex items-center gap-1 hover:text-[var(--text-primary)] cursor-pointer"
                      >
                        <span>Tag</span>
                        {#if tagSortBy === 'name'}
                          {#if tagSortDir === 'asc'}<ArrowUp size={12} />{:else}<ArrowDown size={12} />{/if}
                        {/if}
                      </button>
                    </div>
                    <div class="w-24 text-right">
                      <button
                        type="button"
                        onclick={() => toggleTagSort('count')}
                        data-testid="tag-sort-count"
                        class="inline-flex items-center justify-end gap-1 hover:text-[var(--text-primary)] cursor-pointer ml-auto"
                      >
                        <span>Items</span>
                        {#if tagSortBy === 'count'}
                          {#if tagSortDir === 'asc'}<ArrowUp size={12} />{:else}<ArrowDown size={12} />{/if}
                        {/if}
                      </button>
                    </div>
                  </div>
                  {#each tagFolders as tf (tf.tag)}
                    {@const isTagFocused = focusedTag === tf.tag}
                    <div
                      role="row"
                      tabindex="0"
                      data-tag={tf.tag}
                      onclick={() => { focusedTag = tf.tag; }}
                      ondblclick={() => { focusedTag = tf.tag; selectedTag = tf.tag; }}
                      onkeydown={(e) => { if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); focusedTag = tf.tag; selectedTag = tf.tag; } }}
                      class="rc-row relative ml-0 mr-0 h-[38px] files-central-content border-b border-[var(--border-subtle)]/55 flex items-center text-left text-[13px] cursor-pointer select-none {isTagFocused ? 'bg-[var(--accent-soft)]' : 'rc-row-hover'}"
                    >
                      {#if isTagFocused}
                        <span class="absolute left-0 top-1.5 bottom-1.5 w-[3px] rounded-r-full bg-[var(--accent)]"></span>
                      {/if}
                      <div class="flex-1 min-w-0 flex items-center gap-2.5 pr-4">
                        <Tag size={15} strokeWidth={1.5} class="text-[var(--accent)] shrink-0" />
                        <span class="truncate font-medium text-[var(--text-primary)]">#{tf.tag}</span>
                      </div>
                      <div class="w-24 text-right text-[12px] text-[var(--text-secondary)] tabular-nums">
                        {tf.count}
                      </div>
                    </div>
                  {/each}
                </div>
              {/if}
            {:else if showLoadingIndicator && displayedItems.length === 0}
              <div class="h-full min-h-[300px] flex flex-col items-center justify-center gap-3 px-6 text-center select-none" role="status" aria-live="polite">
                <div class="w-6 h-6 rounded-full border-2 border-[var(--border-color)] border-t-[var(--accent)] animate-spin" aria-hidden="true"></div>
                <div class="flex flex-col gap-1">
                  <p class="text-[14px] font-medium text-[var(--text-primary)]">Loading...</p>
                  <p class="text-[12.5px] text-[var(--text-secondary)]">{section === 'files' ? (currentPath ? '/' + currentPath : 'All files') : 'Please wait'}</p>
                </div>
              </div>
            {:else if section === 'search' && searchListError && searchListItems.length === 0}
              <div class="h-full min-h-[300px] flex flex-col items-center justify-center gap-3 px-6 text-center select-none" role="alert">
                <p class="text-[14px] font-medium text-[var(--danger)]">{searchListError}</p>
                <button
                  type="button"
                  onclick={() => loadSearchResultsPage({ reset: true })}
                  class="h-8 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[12.5px] text-[var(--text-primary)] cursor-pointer"
                >Retry</button>
              </div>
            {:else if !loading && !creatingFolder && (!publicShareToken || routeReady) && displayedItems.length === 0}
              <div class="h-full min-h-[300px] flex flex-col items-center justify-center gap-3 px-6 text-center select-none">
                {#if section === 'search'}
                  <FolderOpen size={44} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">No matching files found</p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">Try a different search query.</p>
                  </div>
                {:else if section === 'trash'}
                  <Trash2 size={40} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">{trashItems.length === 0 ? 'Trash is empty' : 'No entries match the filters'}</p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">{trashItems.length === 0 ? 'Deleted files and folders will appear here.' : 'Reset the filters to see all Trash entries.'}</p>
                  </div>
                {:else if section === 'tags'}
                  <Tag size={40} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">No tagged items yet</p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">Open any file or folder menu → Details to add tags.</p>
                  </div>
                {:else if section === 'shared_others' || section === 'shared_me' || section === 'shares'}
                  <Share2 size={40} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">
                      {section === 'shared_me' ? 'Nothing shared with you' : 'No shared files yet'}
                    </p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">
                      {section === 'shared_me'
                        ? 'Files and folders shared with you will appear here.'
                        : 'Use Share on any file or folder to create a link or invite someone.'}
                    </p>
                  </div>
                {:else if section === 'favorites'}
                  <FolderOpen size={40} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">No favorites yet</p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">Star files or folders to keep them handy here.</p>
                  </div>
                {:else if section === 'recent'}
                  <FolderOpen size={40} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">No recent files</p>
                    <p class="text-[12.5px] text-[var(--text-secondary)]">Recently modified files across your storage will appear here.</p>
                  </div>
                {:else}
                  <FolderOpen size={44} strokeWidth={1.25} class="text-[var(--text-tertiary)] opacity-50" />
                  <div class="flex flex-col gap-1">
                    <p class="text-[14px] font-medium text-[var(--text-primary)]">This folder is empty</p>
                    {#if canEditCurrent}
                      <p class="text-[12.5px] text-[var(--text-secondary)]">Create a new folder or drag &amp; drop files here to upload.</p>
                    {/if}
                  </div>
                  {#if canEditCurrent}
                    <div class="flex items-center gap-2 mt-1">
                      <button
                        onclick={handleCreateFolder}
                        class="h-8 inline-flex items-center gap-1.5 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[12.5px] font-medium text-[var(--text-primary)] cursor-pointer"
                      >
                        <FolderPlus size={14} />
                        <span>New folder</span>
                      </button>
                      <label class="h-8 inline-flex items-center gap-1.5 px-3 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[12.5px] font-medium cursor-pointer">
                        <Upload size={14} />
                        <span>Upload files</span>
                        <input type="file" multiple hidden onchange={(e) => handleUploadFiles(e.target.files)} />
                      </label>
                    </div>
                  {/if}
                {/if}
              </div>
            {:else if publicShareToken && !routeReady}
              <div class="w-full h-full {window.location.hash.startsWith('#/files/') ? 'bg-black' : ''}"></div>
            {:else if viewMode === 'list'}
              <FileList
                items={displayedItems}
                {selectedItem}
                {checkedPaths}
                shiftHeld={alwaysShowChecks || ((shiftHeld || ctrlHeld) && !searchOpen)}
                {creatingFolder}
                {renamingPath}
                {previewCache}
                {sortBy}
                {sortDir}
                onEnsurePreview={ensurePreview}
                onCommitNewFolder={commitNewFolder}
                onCommitRename={(item, newName) => { renamingPath = ''; handleRename(item, newName); }}
                onCancelRename={() => (renamingPath = '')}
                onToggleSort={toggleSort}
                onToggleCheck={toggleCheck}
                onToggleAll={toggleAll}
                onClearChecks={() => (checkedPaths = new Set())}
                onBulkDelete={handleBulkDelete}
                onBulkCut={() => cutItems([...checkedPaths])}
                onOpenFolder={openFolder}
                onSelectItem={selectItem}
                onDoubleClickFile={openFile}
                onContextMenu={openFileContextMenu}
                onShare={openShareModal}
                {isImage}
                trash={section === 'trash'}
                showPath={section === 'search'}
                showIncomingIcon={section !== 'shared_me'}
                scrollContainer={scrollContainerEl}
              />
            {:else}
              <FileGrid
                {folderItems}
                {fileItems}
                {selectedItem}
                {checkedPaths}
                {alwaysShowChecks}
                shiftHeld={alwaysShowChecks || ((shiftHeld || ctrlHeld) && !searchOpen)}
                {renamingPath}
                {previewCache}
                onToggleCheck={toggleCheck}
                onEnsurePreview={ensurePreview}
                onCommitRename={(item, newName) => { renamingPath = ''; handleRename(item, newName); }}
                onCancelRename={() => (renamingPath = '')}
                onOpenFolder={openFolder}
                onSelectItem={selectItem}
                onDoubleClickFile={openFile}
                onContextMenu={openFileContextMenu}
                onShare={openShareModal}
                {isImage}
                trash={section === 'trash'}
                scrollContainer={scrollContainerEl}
              />
            {/if}

        {#if uploadBanner.open && previewIndex < 0}
          <div class="h-20 shrink-0" data-testid="bottom-pill-spacer" aria-hidden="true"></div>
        {/if}
            {#if section === 'search' && searchListItems.length > 0 && (searchListLoadingMore || searchListError || searchListHasMore)}
              <div class="flex items-center justify-center gap-3 py-4 text-[12.5px] text-[var(--text-secondary)]">
                {#if searchListLoadingMore}
                  <span role="status">Loading more results...</span>
                {:else if searchListError}
                  <span class="text-[var(--danger)]">{searchListError}</span>
                  <button
                    type="button"
                    onclick={() => loadSearchResultsPage()}
                    class="h-8 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] text-[var(--text-primary)] cursor-pointer"
                  >Retry</button>
                {:else if searchListHasMore}
                  <button
                    type="button"
                    onclick={() => loadSearchResultsPage()}
                    class="h-8 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)] cursor-pointer"
                  >Load more</button>
                {/if}
              </div>
            {/if}
          {/if}
          {/if}
        </div>
          {#if draggingOver}
            <div class="absolute inset-2 z-30 rounded-xl border-2 border-dashed {dragDropAllowed ? 'border-[var(--accent)] bg-[var(--accent)]/10' : 'border-[var(--border-color)] bg-[var(--bg-surface)]/95'} backdrop-blur-[2px] flex flex-col items-center justify-center gap-2 pointer-events-none">
              <Upload size={36} class={dragDropAllowed ? 'text-[var(--accent)]' : 'text-[var(--text-tertiary)]'} />
              <span class="text-[15px] font-semibold {dragDropAllowed ? 'text-[var(--accent)]' : 'text-[var(--text-primary)]'}">
                {dragDropAllowed ? `Drop files to upload to ${dropTargetLabel}` : 'You cannot drop files in this view'}
              </span>
              {#if !dragDropAllowed}
                <span class="text-[12.5px] text-[var(--text-secondary)]">Open All files to upload files.</span>
              {/if}
            </div>
          {/if}
        </div>
        </div>
        <AutoScrollbar scrollContainer={scrollContainerEl} trackContainer={mainEl} active={isScrolling} zIndex={30} />

        <BottomStatusPill
          open={uploadBanner.open && previewIndex < 0}
          status={uploadBanner.status}
          text={uploadBanner.text}
          percent={uploadBanner.percent}
          onClose={cancelOrCloseUpload}
        />

        {#if false && checkedPaths.size > 0 && previewIndex < 0}
          <SelectionPill
            count={checkedPaths.size}
            {section}
            {busy}
            activeSingle={checkedPaths.size === 1 ? checkedItems[0] : null}
            publicShare={Boolean(publicShareToken)}
            canEdit={canEditCurrent}
            editDisabled={isReadOnlyIncomingShare || (checkedItems.length > 0 && checkedItems.every((i) => !canDeleteItem(i)))}
            onClear={() => { checkedPaths = new Set(); selectedItem = null; selMenuOpen = false; }}
            onRestore={() => restoreTrashItems(checkedItems)}
            onDownload={() => downloadSelectedItems()}
            onCut={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              cutItems([...checkedPaths], { fromCounter: false, origin: { x: r.left + r.width / 2, y: r.top + r.height / 2 } });
            }}
            onShare={() => { if (checkedPaths.size === 1 && checkedItems[0]) openShareModal(checkedItems[0]); }}
            onOpenMenu={openSelectionMenu}
          />
        {/if}

      </main>

      {#if !publicShareToken && inspectorOpen && section !== 'shares' && section !== 'activity'}
        {#if section === 'trash'}
          <TrashInspector
            {selectedItem}
            {checkedItems}
            {trashItems}
            itemsCount={trashItems.length}
            {busy}
            {isImage}
            onRestore={restoreTrashItems}
            onPermanentDelete={requestTrashPermanentDelete}
            onEmptyTrash={requestEmptyTrash}
            onClearChecks={() => (checkedPaths = new Set())}
            onClose={closeInspector}
          />
        {:else}
        <Inspector
          {selectedItem}
          {checkedItems}
          {currentPath}
          {previewCache}
          previewActive={previewIndex >= 0}
          {tagsMap}
          allTags={tagFolders.map((t) => t.tag)}
          {targetShares}
          {itemActivity}
          {fileVersions}
          {versionsLoading}
          restoreLoading={versionRestoreLoading}
          {versionsError}
          onRestoreVersion={restoreVersion}
          onRequestDeleteVersion={requestVersionDelete}
          onDownloadVersion={downloadVersion}
          {shareLoading}
          {copiedId}
          {isImage}
          {fileUrl}
          onDownloadZip={(it) => downloadZip(auth, [it.path])}
          onMove={(it) => cutItems([it.path], previewIndex >= 0 ? 'inspector' : false)}
          onToggleFav={handleToggleFav}
          onRename={isReadOnlyIncomingShare || !canEditCurrent ? null : handleRename}
          onAddTag={addTag}
          onRemoveTag={removeTag}
          onCreateShare={() => selectedItem && openShareModal(selectedItem)}
          onCopyLink={copyLink}
          onDeleteShare={handleDeleteShare}
          onDelete={handleDelete}
          onClearChecks={() => (checkedPaths = new Set())}
          onClose={closeInspector}
        />
        {/if}
      {/if}
      </div>
      </div>
    </div>
  </div>

  <SearchDialog
    open={searchOpen}
    bind:searchQuery
    {searchResults}
    resultItems={searchDialogItems}
    {recentItems}
    recentLoading={recentLoading}
    {previewCache}
    {isImage}
    onEnsurePreview={ensurePreview}
    {searching}
    {searchError}
    {onSearchInput}
    onOpenSearchList={openSearchResultsList}
    onSelectSearchResult={async (res) => {
      const fromUrl = (res.resourceUrl || '').replace(/^\/remote\.php\/dav\/files\/[^/]+\//, '');
      const dir = fromUrl
        ? (fromUrl.includes('/') ? fromUrl.slice(0, fromUrl.lastIndexOf('/')) : '')
        : (res.subline || '').replace(/^\/+|\/+$/g, '');
      const targetName = res.title || '';
      const targetPath = targetName ? (dir ? `${dir}/${targetName}` : targetName) : fromUrl;
      const isDir = res.isDir || res.resourceType === 'collection';
      const folderPath = res.path || mapSearchResult(res).path || targetPath;
      if (previewIndex >= 0) closeImagePreview(false);
      section = 'files';
      searchOpen = false;
      if (isDir) {
        addRecentItem({ path: folderPath, isDir: true });
        await loadDirectory(folderPath);
        return;
      }
      await loadDirectory(dir);
      const found = items.find((i) => i.path === targetPath || i.name === targetName);
      if (found) openFile(found);
    }}
    onSelectRecent={async (item) => {
      searchOpen = false;
      if (previewIndex >= 0) closeImagePreview(false);
      if (item.isDir) {
        openFolder(item);
        return;
      }
      const path = item.path || '';
      const dir = path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '';
      section = 'files';
      await loadDirectory(dir);
      const found = items.find((entry) => entry.path === path || entry.name === item.name) || item;
      if (found) openFile(found);
    }}
    onClose={() => (searchOpen = false)}
  />

  <Toasts {toasts} onDismiss={dismissToast} />

  <ConfirmDialog
    open={!!trashConfirm}
    title={trashConfirm?.title || ''}
    message={trashConfirm?.message || ''}
    confirmLabel={trashConfirm?.confirmLabel || 'Confirm'}
    danger={true}
    loading={busy}
    onConfirm={confirmTrashAction}
    onClose={() => (trashConfirm = null)}
  />

  <ConfirmDialog
    open={!!versionDeleteTarget}
    title="Delete version?"
    message="This version will be permanently deleted."
    confirmLabel="Delete"
    danger={true}
    loading={versionDeleteLoading}
    onConfirm={confirmVersionDelete}
    onClose={() => { if (!versionDeleteLoading) versionDeleteTarget = null; }}
  />

  {#if marquee?.active}
    <div
      style="left: {marquee.rect.left}px; top: {marquee.rect.top}px; width: {Math.max(0, marquee.rect.right - marquee.rect.left)}px; height: {Math.max(0, marquee.rect.bottom - marquee.rect.top)}px;"
      class="fixed z-40 border border-[var(--accent)] bg-[var(--accent)]/15 rounded-[2px] pointer-events-none"
    ></div>
  {/if}

  {#if selMenuOpen && selMenuPointer}
    <MenuPopup
      x={selMenuPointer.x}
      y={selMenuPointer.y}
      pointer={selMenuPointer}
      items={selectionMenuItems}
      onClose={() => { selMenuOpen = false; selMenuPointer = null; }}
    />
  {/if}

  <ContextMenu
    item={contextMenu.item}
    x={contextMenu.x}
    y={contextMenu.y}
    publicShare={Boolean(publicShareToken)}
    canEdit={canEditCurrent}
    editDisabled={isReadOnlyIncomingShare || (checkedPaths.size <= 1 && contextMenu.item ? !canDeleteItem(contextMenu.item) : checkedItems.length > 0 && checkedItems.every((i) => !canDeleteItem(i)))}
    isChecked={contextMenu.item ? checkedPaths.has(contextMenu.item.path) : false}
    checkedCount={checkedPaths.size}
    allCheckedFavorite={checkedItems.length > 0 && checkedItems.every((i) => i.favorite)}
    {fileUrl}
    onToggleSelect={(item) => {
      const idx = displayedItems.findIndex((i) => i.path === item.path);
      toggleCheck(item.path, idx >= 0 ? idx : 0, false);
    }}
    onToggleFav={handleToggleFav}
    onBulkFavorite={handleBulkFavorite}
    onOpen={(item) => (item.isDir ? openFolder(item) : openFile(item))}
    onRename={(item) => { selectItem(item); renamingPath = item.path; }}
    onMove={(item, origin) => cutItems([item.path], 'pointer', origin)}
    onBulkMove={(origin) => cutItems([...checkedPaths], 'pointer', origin)}
    onShare={(item) => { selectItem(item); openShareModal(item); }}
    onDetails={(item) => { selectItem(item); openDetailsModal(item); }}
    onDelete={handleDelete}
    onBulkDelete={handleBulkDelete}
    onRestore={restoreTrashItems}
    onPermanentDelete={requestTrashPermanentDelete}
    trash={section === 'trash'}
    onClose={() => (contextMenu = { item: null, x: 0, y: 0 })}
  />

  <SettingsModal
    open={settingsOpen}
    {user}
    {auth}
    onAvatarChange={(v) => (avatarVersion = v)}
    {theme}
    {accent}
    {viewMode}
    {sortBy}
    {alwaysShowChecks}
    onSetTheme={(t) => (theme = t)}
    onSetAccent={(a) => (accent = a)}
    onSetViewMode={(m) => (viewMode = m)}
    onSetSortBy={(s) => (sortBy = s)}
    onSetAlwaysShowChecks={(v) => (alwaysShowChecks = v)}
    onPasswordChanged={(newPw) => {
      const token = btoa(unescape(encodeURIComponent(`${user}:${newPw}`)));
      auth = `Basic ${token}`;
      localStorage.setItem('rc_auth', auth);
    }}
    onClose={() => (settingsOpen = false)}
  />

  <ShareModal
    open={shareModalOpen}
    item={shareModalItem}
    itemsCount={checkedPaths.size > 1 ? checkedPaths.size : 1}
    shares={targetShares}
    loading={shareLoading}
    error={shareError}
    {copiedId}
    {isImage}
    currentUser={user}
    ownerId={shareModalItem?.sharedBy || user}
    onCreateLink={(opts) => handleCreateShare(opts)}
    onShareUser={(opts) => handleCreateShare({ shareType: 0, ...opts })}
    onSearchSharees={(q) => searchSharees(auth, q)}
    onCopyLink={copyLink}
    onDeleteShare={handleDeleteShare}
    onClose={() => { shareModalOpen = false; shareError = ''; }}
  />

  <DetailsModal
    open={detailsModalOpen}
    item={detailsModalItem}
    tags={detailsModalItem ? (tagsMap[detailsModalItem.path] || []) : []}
    allTags={tagFolders.map((t) => t.tag)}
    shares={targetShares}
    activity={itemActivity}
    {copiedId}
    {isImage}
    onAddTag={addTag}
    onRemoveTag={removeTag}
    onCopyLink={copyLink}
    onDeleteShare={handleDeleteShare}
    onOpenShare={openShareModal}
    onClose={() => (detailsModalOpen = false)}
  />
{/if}

{#if auth && qrConfirmToken}
  <div class="fixed inset-0 z-[120] bg-black/45 backdrop-blur-[2px] flex items-center justify-center p-4" data-testid="qr-confirm-modal">
    <div class="w-full max-w-[360px] rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] p-6 shadow-2xl flex flex-col gap-3.5 text-center">
      <h2 class="text-[16px] font-semibold text-[var(--text-primary)]">Confirm QR Sign-in</h2>
      {#if qrConfirmDone}
        <p class="text-[13px] text-emerald-600 font-medium">Signed in on the other device.</p>
      {:else}
        <p class="text-[12.5px] text-[var(--text-secondary)]">
          Allow another device to sign in as <strong class="text-[var(--text-primary)]">{user}</strong>?
        </p>
        {#if qrConfirmError}
          <div class="bg-red-500/10 text-[var(--danger)] border border-[var(--danger)]/30 px-3 py-2 rounded-md text-[12px]">
            {qrConfirmError}
          </div>
        {/if}
        <div class="flex items-center gap-2 pt-1">
          <button
            type="button"
            onclick={dismissQrConfirm}
            disabled={qrConfirmBusy}
            class="flex-1 h-9 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)] text-[12.5px] font-medium cursor-pointer disabled:opacity-50"
          >Cancel</button>
          <button
            type="button"
            onclick={confirmQrSignIn}
            disabled={qrConfirmBusy}
            data-testid="qr-confirm-btn"
            class="flex-1 h-9 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[12.5px] font-medium cursor-pointer disabled:opacity-50"
          >{qrConfirmBusy ? 'Confirming...' : 'Confirm sign-in'}</button>
        </div>
      {/if}
    </div>
  </div>
{/if}

<Tooltip />
