<script>
  import {
    SlidersHorizontal,
    Paintbrush,
    FolderCog,
    Info,
    X,
    QrCode,
    Copy,
    Check,
    Trash2,
    Monitor,
    Smartphone,
    ExternalLink,
    RefreshCw,
    ArrowUpRight,
    ArrowLeft,
    ChevronRight,
  } from 'lucide-svelte';
  import QrCodeSvg from './ui/QrCode.svelte';

  const GITHUB_REPO = 'keeojxexod/rustcloud';
  const GITHUB_URL = `https://github.com/${GITHUB_REPO}`;
  const GITHUB_RELEASE_API = `https://api.github.com/repos/${GITHUB_REPO}/releases/latest`;
  const RELEASE_CACHE_KEY = 'rc_latest_release_cache';
  const RELEASE_CACHE_TTL_MS = 30 * 60 * 1000;

  let {
    open = false,
    user = '',
    auth = '',
    theme = 'light',
    accent = 'cobalt',
    viewMode = 'list',
    sortBy = 'name',
    alwaysShowChecks = false,
    onSetTheme,
    onSetAccent,
    onSetViewMode,
    onSetSortBy,
    onSetAlwaysShowChecks,
    onAvatarChange,
    onPasswordChanged,
    onClose,
  } = $props();

  let avatarVersion = $state(Date.now());
  let avatarBusy = $state(false);
  let avatarError = $state('');
  let avatarInputEl = $state(null);

  async function handleAvatarUpload(event) {
    const file = event.target?.files?.[0];
    if (!file) return;
    avatarBusy = true;
    avatarError = '';
    try {
      const form = new FormData();
      form.append('files[]', file);
      const res = await fetch('/index.php/avatar/', {
        method: 'POST',
        headers: authHeader(),
        body: form,
      });
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw new Error(text || `Upload failed (${res.status})`);
      }
      avatarVersion = Date.now();
      onAvatarChange?.(avatarVersion);
    } catch (err) {
      avatarError = err.message || 'Failed to upload avatar';
    } finally {
      avatarBusy = false;
      if (avatarInputEl) avatarInputEl.value = '';
    }
  }

  async function handleAvatarReset() {
    avatarBusy = true;
    avatarError = '';
    try {
      const res = await fetch('/index.php/avatar/', {
        method: 'DELETE',
        headers: authHeader(),
      });
      if (!res.ok) {
        throw new Error(`Reset failed (${res.status})`);
      }
      avatarVersion = Date.now();
      onAvatarChange?.(avatarVersion);
    } catch (err) {
      avatarError = err.message || 'Failed to reset avatar';
    } finally {
      avatarBusy = false;
    }
  }

  const accentPresets = [
    { id: 'cobalt', label: 'Cobalt Blue', hex: '#2563EB' },
    { id: 'sky', label: 'Sky Cyan', hex: '#0284C7' },
    { id: 'teal', label: 'Teal', hex: '#0D9488' },
    { id: 'emerald', label: 'Emerald', hex: '#059669' },
    { id: 'indigo', label: 'Indigo', hex: '#4F46E5' },
    { id: 'violet', label: 'Violet', hex: '#7C3AED' },
    { id: 'orchid', label: 'Orchid Magenta', hex: '#C026D3' },
    { id: 'rose', label: 'Rose', hex: '#E11D48' },
    { id: 'coral', label: 'Coral', hex: '#EA580C' },
    { id: 'amber', label: 'Warm Amber', hex: '#D97706' },
    { id: 'slate', label: 'Cool Slate', hex: '#475569' },
  ];

  const officialClients = [
    {
      label: 'Desktop app',
      sub: 'Windows, macOS, Linux',
      href: 'https://nextcloud.com/install/#install-clients',
      icon: Monitor,
    },
    {
      label: 'Google Play',
      sub: 'Android',
      href: 'https://play.google.com/store/apps/details?id=com.nextcloud.client',
      icon: Smartphone,
    },
    {
      label: 'F-Droid',
      sub: 'Android (FOSS)',
      href: 'https://f-droid.org/packages/com.nextcloud.client/',
      icon: Smartphone,
    },
    {
      label: 'App Store',
      sub: 'iOS & iPadOS',
      href: 'https://apps.apple.com/app/nextcloud/id1125420102',
      icon: Smartphone,
    },
  ];

  let activeTab = $state('general');
  let mobileDetailOpen = $state(false);
  let dialogEl = $state(null);
  let wasOpen = false;

  let appPasswords = $state([]);
  let appPassLoading = $state(false);
  let appPassError = $state('');
  let deviceName = $state('Mobile app');
  let createdQr = $state(null); // { id, name, token, ncLoginUri }
  let qrCopied = $state(false);

  let copiedKey = $state('');
  let serverInfo = $state(null);
  let serverInfoLoading = $state(false);
  let serverInfoError = $state('');

  let latestRelease = $state(null); // { tag, url, name }
  let releaseCheckLoading = $state(false);
  let releaseCheckError = $state('');

  let oldPassword = $state('');
  let newPassword = $state('');
  let confirmPassword = $state('');
  let pwBusy = $state(false);
  let pwError = $state('');
  let pwSuccess = $state('');

  async function handleChangePassword(e) {
    e.preventDefault();
    pwError = '';
    pwSuccess = '';
    if (newPassword !== confirmPassword) {
      pwError = 'New passwords do not match';
      return;
    }
    if (newPassword.length < 8 || !/[a-zA-Zа-яА-Я]/.test(newPassword) || !/[0-9\W_]/.test(newPassword)) {
      pwError = 'Password must be at least 8 characters with a letter and a digit or symbol';
      return;
    }
    pwBusy = true;
    try {
      const res = await fetch('/api/change-password', {
        method: 'POST',
        headers: { ...authHeader(), 'Content-Type': 'application/json' },
        body: JSON.stringify({ oldPassword, newPassword }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `Failed (${res.status})`);
      }
      const savedNew = newPassword;
      oldPassword = '';
      newPassword = '';
      confirmPassword = '';
      pwSuccess = 'Password updated';
      onPasswordChanged?.(savedNew);
    } catch (err) {
      pwError = err.message || 'Failed to change password';
    } finally {
      pwBusy = false;
    }
  }

  let serverOrigin = $derived(typeof window !== 'undefined' ? window.location.origin : '');
  let webdavUrl = $derived(
    serverOrigin && user
      ? `${serverOrigin}/remote.php/dav/files/${encodeURIComponent(user)}`
      : `${serverOrigin}/remote.php/dav/files/`,
  );

  function parseSemver(ver) {
    return String(ver || '')
      .replace(/^v/i, '')
      .split('-')[0]
      .split('.')
      .map((n) => parseInt(n, 10) || 0);
  }

  function isNewerVersion(candidate, current) {
    if (!candidate || !current) return false;
    const a = parseSemver(candidate);
    const b = parseSemver(current);
    const len = Math.max(a.length, b.length, 3);
    for (let i = 0; i < len; i += 1) {
      const av = a[i] || 0;
      const bv = b[i] || 0;
      if (av > bv) return true;
      if (av < bv) return false;
    }
    return false;
  }

  let hasUpdate = $derived(
    !!(latestRelease?.tag && serverInfo?.appVersion && isNewerVersion(latestRelease.tag, serverInfo.appVersion)),
  );

  function formatBytes(bytes) {
    if (bytes == null || Number.isNaN(bytes)) return '—';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let v = Number(bytes);
    let idx = 0;
    while (v >= 1024 && idx < units.length - 1) {
      v /= 1024;
      idx += 1;
    }
    return `${v.toFixed(v >= 100 || idx === 0 ? 0 : 1)} ${units[idx]}`;
  }

  function formatUptime(secs) {
    if (secs == null) return '—';
    const s = Math.max(0, Math.floor(secs));
    const d = Math.floor(s / 86400);
    const h = Math.floor((s % 86400) / 3600);
    const m = Math.floor((s % 3600) / 60);
    if (d > 0) return `${d}d ${h}h ${m}m`;
    if (h > 0) return `${h}h ${m}m`;
    return `${m}m ${s % 60}s`;
  }

  function authHeader() {
    if (!auth) return {};
    return typeof auth === 'string' && auth.startsWith('Basic ')
      ? { Authorization: auth }
      : { Authorization: `Basic ${auth}` };
  }

  async function copyText(key, text) {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      copiedKey = key;
      setTimeout(() => {
        if (copiedKey === key) copiedKey = '';
      }, 1800);
    } catch {}
  }

  async function loadServerInfo() {
    if (!auth) return;
    serverInfoLoading = true;
    serverInfoError = '';
    try {
      const res = await fetch('/api/server-info', { headers: authHeader() });
      if (!res.ok) throw new Error(`Failed (${res.status})`);
      serverInfo = await res.json();
    } catch (err) {
      serverInfoError = err.message || 'Failed to load server info';
    } finally {
      serverInfoLoading = false;
    }
  }

  async function checkLatestRelease(force = false) {
    if (!force) {
      try {
        const raw = sessionStorage.getItem(RELEASE_CACHE_KEY);
        if (raw) {
          const parsed = JSON.parse(raw);
          if (parsed && Date.now() - parsed.checkedAt < RELEASE_CACHE_TTL_MS) {
            latestRelease = parsed.release;
            return;
          }
        }
      } catch {}
    }
    releaseCheckLoading = true;
    releaseCheckError = '';
    try {
      const res = await fetch(GITHUB_RELEASE_API, {
        headers: { Accept: 'application/vnd.github+json' },
      });
      if (!res.ok) throw new Error(`GitHub API ${res.status}`);
      const data = await res.json();
      const release = {
        tag: data.tag_name || '',
        name: data.name || data.tag_name || '',
        url: data.html_url || `${GITHUB_URL}/releases`,
      };
      latestRelease = release;
      try {
        sessionStorage.setItem(
          RELEASE_CACHE_KEY,
          JSON.stringify({ checkedAt: Date.now(), release }),
        );
      } catch {}
    } catch (err) {
      releaseCheckError = err.message || 'Could not check releases';
    } finally {
      releaseCheckLoading = false;
    }
  }

  async function loadAppPasswords() {
    if (!auth) return;
    appPassLoading = true;
    appPassError = '';
    try {
      const res = await fetch('/api/app-passwords', { headers: authHeader() });
      if (!res.ok) throw new Error(`Failed (${res.status})`);
      appPasswords = await res.json();
    } catch (err) {
      appPassError = err.message || 'Failed to load app passwords';
    } finally {
      appPassLoading = false;
    }
  }

  async function createQrAppPassword() {
    appPassLoading = true;
    appPassError = '';
    try {
      const res = await fetch('/api/app-passwords', {
        method: 'POST',
        headers: { ...authHeader(), 'Content-Type': 'application/json' },
        body: JSON.stringify({ name: deviceName.trim() || 'Mobile app' }),
      });
      if (!res.ok) throw new Error(`Failed (${res.status})`);
      createdQr = await res.json();
      await loadAppPasswords();
    } catch (err) {
      appPassError = err.message || 'Failed to create app password';
    } finally {
      appPassLoading = false;
    }
  }

  async function revokeAppPassword(id) {
    appPassError = '';
    try {
      const res = await fetch(`/api/app-passwords/${encodeURIComponent(id)}`, {
        method: 'DELETE',
        headers: authHeader(),
      });
      if (!res.ok && res.status !== 204) throw new Error(`Revoke failed (${res.status})`);
      if (createdQr?.id === id) createdQr = null;
      appPasswords = appPasswords.filter((p) => p.id !== id);
    } catch (err) {
      appPassError = err.message || 'Failed to revoke app password';
    }
  }

  async function copyNcUri() {
    if (!createdQr?.ncLoginUri) return;
    try {
      await navigator.clipboard.writeText(createdQr.ncLoginUri);
      qrCopied = true;
      setTimeout(() => {
        qrCopied = false;
      }, 1800);
    } catch {}
  }

  $effect(() => {
    if (open && !wasOpen) {
      activeTab = 'general';
      mobileDetailOpen = false;
      loadServerInfo();
      checkLatestRelease(false);
    }
    wasOpen = open;

    if (open) {
      setTimeout(() => dialogEl?.focus(), 0);
      if (activeTab === 'devices') loadAppPasswords();
      if (activeTab === 'about' && !serverInfo && !serverInfoLoading) loadServerInfo();
    } else {
      createdQr = null;
      appPassError = '';
      oldPassword = '';
      newPassword = '';
      confirmPassword = '';
      pwError = '';
      pwSuccess = '';
    }
  });

  const navItems = [
    { id: 'general', label: 'General', icon: SlidersHorizontal },
    { id: 'appearance', label: 'Appearance', icon: Paintbrush },
    { id: 'files', label: 'Files', icon: FolderCog },
    { id: 'devices', label: 'Devices & QR', icon: QrCode },
    { id: 'about', label: 'About', icon: Info },
  ];
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onclick={onClose}
    class="rc-modal-overlay fixed inset-0 z-[80] flex items-center justify-center p-0 sm:p-4"
  >
    <div
      bind:this={dialogEl}
      onclick={(e) => e.stopPropagation()}
      onkeydown={(e) => {
        if (e.key === 'Escape') {
          e.stopPropagation();
          if (typeof window !== 'undefined' && window.innerWidth < 640 && mobileDetailOpen) {
            mobileDetailOpen = false;
          } else {
            onClose?.();
          }
        } else e.stopPropagation();
      }}
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-label="Settings"
      class="rc-modal-panel w-full h-full max-w-none max-h-none !rounded-none sm:!rounded-[8px] sm:max-w-[840px] sm:h-[560px] sm:max-h-[90vh] bg-[var(--bg-surface)] border-0 sm:border border-[var(--border-color)] shadow-2xl overflow-hidden flex flex-col sm:flex-row select-none"
    >
      <!-- Sidebar on desktop; full-screen vertical category list on mobile -->
      <nav class="{mobileDetailOpen ? 'hidden sm:flex' : 'flex'} w-full sm:w-[210px] flex-1 sm:flex-initial shrink-0 bg-[var(--bg-sidebar)] sm:border-r border-[var(--border-color)] flex-col overflow-y-auto">
        <div class="rc-modal-header justify-between px-5 sm:hidden shrink-0">
          <h2 class="text-[17px] font-semibold text-[var(--text-primary)] tracking-tight">Settings</h2>
          <button
            onclick={onClose}
            title="Close"
            class="rc-dialog-close"
          >
            <X size={16} />
          </button>
        </div>
        <div class="hidden sm:block px-5 pt-4 pb-2 text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">
          Preferences
        </div>
        <div class="p-3 sm:px-3 sm:pt-0 sm:pb-3 flex flex-col gap-1 sm:gap-0.5">
          {#each navItems as item}
            {@const Icon = item.icon}
            <button
              onclick={() => { activeTab = item.id; mobileDetailOpen = true; }}
              class="flex items-center justify-between gap-2 px-3.5 py-3 sm:px-2.5 sm:py-1.5 rounded-lg sm:rounded-md text-[14.5px] sm:text-[13px] text-left cursor-pointer transition-colors whitespace-nowrap shrink-0 {activeTab === item.id
                ? 'bg-[var(--bg-surface)] sm:bg-[var(--bg-active)] text-[var(--text-primary)] sm:text-[var(--text-active)] font-medium shadow-xs sm:shadow-none border border-[var(--border-color)] sm:border-0'
                : 'bg-[var(--bg-surface)] sm:bg-transparent text-[var(--text-primary)] sm:text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] border border-[var(--border-color)] sm:border-0'}"
            >
              <span class="flex items-center gap-3 sm:gap-2.5 min-w-0">
                <Icon size={17} class="shrink-0 sm:w-[15px] sm:h-[15px] text-[var(--accent)] sm:text-current" />
                <span>{item.label}</span>
              </span>
              <span class="flex items-center gap-2 shrink-0">
                {#if item.id === 'about' && hasUpdate}
                  <span class="w-2 h-2 rounded-full bg-[var(--accent)] shrink-0" title="New release available"></span>
                {/if}
                <ChevronRight size={16} class="text-[var(--text-tertiary)] sm:hidden" />
              </span>
            </button>
          {/each}
        </div>
      </nav>

      <!-- Right content pane (desktop always visible; mobile shown when a category is selected) -->
      <div class="{mobileDetailOpen ? 'flex' : 'hidden sm:flex'} flex-1 min-w-0 min-h-0 flex-col overflow-hidden">
        <div class="rc-modal-header justify-between px-4 sm:px-6 shrink-0">
          <div class="flex items-center gap-2.5 min-w-0">
            <button
              type="button"
              onclick={() => (mobileDetailOpen = false)}
              aria-label="Back to settings"
              title="Back"
              class="sm:hidden w-8 h-8 -ml-1 rounded-md flex items-center justify-center text-[var(--text-primary)] hover:bg-[var(--bg-hover)] active:scale-[0.95] cursor-pointer shrink-0"
            >
              <ArrowLeft size={18} />
            </button>
            <h2 class="text-[16px] sm:text-[17px] font-semibold text-[var(--text-primary)] tracking-tight truncate">
              {#if activeTab === 'general'}
                General
              {:else if activeTab === 'devices'}
                Devices & QR
              {:else if activeTab === 'appearance'}
                Interface and theme
              {:else if activeTab === 'files'}
                Files
              {:else}
                About Rustcloud
              {/if}
            </h2>
          </div>
          <button
            onclick={onClose}
            title="Close"
            class="rc-dialog-close shrink-0"
          >
            <X size={16} />
          </button>
        </div>

        <div
          class="flex-1 min-h-0 overflow-y-auto px-5 sm:px-6 pt-4 sm:pt-5 pb-5 sm:pb-6 flex flex-col gap-4"
          style="scrollbar-gutter: stable;"
        >
          {#if hasUpdate}
            <div class="rounded-xl border border-[var(--accent)]/35 bg-[var(--accent-subtle)] px-4 py-2.5 flex items-center justify-between gap-3">
              <div class="min-w-0 flex flex-col gap-0.5">
                <span class="text-[12.5px] font-semibold text-[var(--text-primary)]">
                  New release available: {latestRelease.tag}
                </span>
                <span class="text-[11.5px] text-[var(--text-secondary)]">
                  Current server version is v{serverInfo.appVersion}
                </span>
              </div>
              <a
                href={latestRelease.url}
                target="_blank"
                rel="noopener noreferrer"
                class="h-7 px-2.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[11.5px] font-medium inline-flex items-center gap-1 shrink-0"
              >
                <span>View release</span>
                <ArrowUpRight size={13} />
              </a>
            </div>
          {/if}

          {#if activeTab === 'general'}
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex items-center gap-3">
                  <div class="relative w-12 h-12 rounded-full overflow-hidden bg-[var(--bg-subtle)] border border-[var(--border-color)] shrink-0">
                    {#if user}
                      <img
                        src={`/remote.php/dav/avatars/${encodeURIComponent(user)}/128.png?v=${avatarVersion}`}
                        alt={user}
                        class="w-full h-full object-cover"
                      />
                    {/if}
                  </div>
                  <div class="flex flex-col gap-0.5">
                    <span class="text-[13px] font-medium text-[var(--text-primary)]">Avatar</span>
                    <span class="text-[12px] text-[var(--text-secondary)]">Square PNG or JPEG, up to 20 MB</span>
                  </div>
                </div>
                <div class="flex items-center gap-1.5">
                  <input
                    bind:this={avatarInputEl}
                    type="file"
                    accept="image/png,image/jpeg"
                    class="hidden"
                    onchange={handleAvatarUpload}
                  />
                  <button
                    type="button"
                    disabled={avatarBusy}
                    onclick={() => avatarInputEl?.click()}
                    class="h-8 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[12px] font-medium text-[var(--text-primary)] cursor-pointer transition-all disabled:opacity-50"
                  >
                    {avatarBusy ? 'Saving...' : 'Upload'}
                  </button>
                  <button
                    type="button"
                    disabled={avatarBusy}
                    onclick={handleAvatarReset}
                    class="h-8 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] active:scale-[0.97] text-[12px] font-medium text-[var(--text-secondary)] cursor-pointer transition-all disabled:opacity-50"
                  >
                    Reset
                  </button>
                </div>
              </div>
              {#if avatarError}
                <div class="px-4 py-2 text-[12px] text-[var(--danger)] bg-red-500/5">
                  {avatarError}
                </div>
              {/if}
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Account</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Currently signed in user</span>
                </div>
                <span class="text-[12.5px] font-medium text-[var(--text-primary)] px-2.5 py-1 rounded-md bg-[var(--bg-subtle)] border border-[var(--border-color)] select-text">
                  {user}
                </span>
              </div>
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Language</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Interface display language</span>
                </div>
                <span class="text-[12.5px] text-[var(--text-secondary)]">English</span>
              </div>
            </div>

            <form
              onsubmit={handleChangePassword}
              class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3"
            >
              <div class="flex flex-col gap-0.5">
                <span class="text-[13px] font-medium text-[var(--text-primary)]">Change password</span>
                <span class="text-[12px] text-[var(--text-secondary)]">
                  Minimum 8 characters, including at least one letter and one digit or symbol
                </span>
              </div>
              {#if pwError}
                <div class="text-[12px] text-[var(--danger)] bg-red-500/5 border border-red-500/20 rounded-md px-3 py-1.5">
                  {pwError}
                </div>
              {/if}
              {#if pwSuccess}
                <div class="text-[12px] text-emerald-600 dark:text-emerald-400 bg-emerald-500/10 border border-emerald-500/20 rounded-md px-3 py-1.5">
                  {pwSuccess}
                </div>
              {/if}
              <div class="grid grid-cols-1 sm:grid-cols-3 gap-2">
                <input
                  type="password"
                  placeholder="Current password"
                  bind:value={oldPassword}
                  required
                  autocomplete="current-password"
                  class="h-8 px-2.5 text-[12.5px] rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
                />
                <input
                  type="password"
                  placeholder="New password"
                  bind:value={newPassword}
                  required
                  autocomplete="new-password"
                  class="h-8 px-2.5 text-[12.5px] rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
                />
                <input
                  type="password"
                  placeholder="Confirm new password"
                  bind:value={confirmPassword}
                  required
                  autocomplete="new-password"
                  class="h-8 px-2.5 text-[12.5px] rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
                />
              </div>
              <div class="flex justify-end">
                <button
                  type="submit"
                  disabled={pwBusy}
                  class="h-8 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[12px] font-medium text-[var(--text-primary)] cursor-pointer disabled:opacity-50"
                >
                  {pwBusy ? 'Updating...' : 'Update password'}
                </button>
              </div>
            </form>
          {:else if activeTab === 'devices'}
            <div class="flex flex-col gap-4">
              <!-- Official Nextcloud clients -->
              <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Official Nextcloud clients</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Download desktop or mobile sync apps and connect with an app password or QR code.</span>
                </div>
                <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
                  {#each officialClients as c}
                    {@const CIcon = c.icon}
                    <a
                      href={c.href}
                      target="_blank"
                      rel="noopener noreferrer"
                      class="flex items-center justify-between gap-2.5 px-3 py-2 rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] transition-colors"
                    >
                      <span class="flex items-center gap-2.5 min-w-0">
                        <CIcon size={16} class="text-[var(--accent)] shrink-0" />
                        <span class="flex flex-col min-w-0">
                          <span class="text-[12.5px] font-medium text-[var(--text-primary)] truncate">{c.label}</span>
                          <span class="text-[11px] text-[var(--text-secondary)] truncate">{c.sub}</span>
                        </span>
                      </span>
                      <ExternalLink size={13} class="text-[var(--text-tertiary)] shrink-0" />
                    </a>
                  {/each}
                </div>
              </div>

              <!-- Server & WebDAV connection settings -->
              <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
                <div class="px-4 py-3 flex items-center justify-between gap-3">
                  <div class="min-w-0 flex flex-col gap-0.5">
                    <span class="text-[12px] text-[var(--text-secondary)]">Server address</span>
                    <span class="text-[12.5px] font-mono text-[var(--text-primary)] truncate select-text">{serverOrigin}</span>
                  </div>
                  <button
                    type="button"
                    onclick={() => copyText('origin', serverOrigin)}
                    class="h-7 px-2.5 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[11.5px] text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer shrink-0"
                  >
                    {#if copiedKey === 'origin'}<Check size={12} class="text-emerald-500" />{:else}<Copy size={12} />{/if}
                    <span>{copiedKey === 'origin' ? 'Copied' : 'Copy'}</span>
                  </button>
                </div>
                <div class="px-4 py-3 flex items-center justify-between gap-3">
                  <div class="min-w-0 flex flex-col gap-0.5">
                    <span class="text-[12px] text-[var(--text-secondary)]">WebDAV URL</span>
                    <span class="text-[12.5px] font-mono text-[var(--text-primary)] truncate select-text">{webdavUrl}</span>
                  </div>
                  <button
                    type="button"
                    onclick={() => copyText('webdav', webdavUrl)}
                    class="h-7 px-2.5 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[11.5px] text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer shrink-0"
                  >
                    {#if copiedKey === 'webdav'}<Check size={12} class="text-emerald-500" />{:else}<Copy size={12} />{/if}
                    <span>{copiedKey === 'webdav' ? 'Copied' : 'Copy'}</span>
                  </button>
                </div>
                <div class="px-4 py-2.5 flex flex-wrap items-center justify-between gap-2 text-[12px]">
                  <span class="text-[var(--text-secondary)]">
                    Login: <strong class="text-[var(--text-primary)] select-text">{user}</strong> · Password or app password
                  </span>
                  <a
                    href="https://docs.nextcloud.com/server/latest/user_manual/en/files/access_webdav.html"
                    target="_blank"
                    rel="noopener noreferrer"
                    class="text-[var(--accent)] hover:underline inline-flex items-center gap-1"
                  >
                    <span>WebDAV guide</span>
                    <ExternalLink size={12} />
                  </a>
                </div>
              </div>

              <!-- QR login -->
              <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Mobile app QR code</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Generate a dedicated app password and scan the QR code in the Nextcloud mobile app.</span>
                </div>
                <div class="flex flex-col sm:flex-row items-stretch sm:items-center gap-2">
                  <input
                    type="text"
                    bind:value={deviceName}
                    placeholder="Device name (e.g. Pixel 9)"
                    class="flex-1 h-8 px-2.5 text-[12.5px] rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] select-text"
                  />
                  <button
                    type="button"
                    disabled={appPassLoading}
                    onclick={createQrAppPassword}
                    data-testid="generate-mobile-qr-btn"
                    class="h-8 px-3 rounded-[6px] bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[12.5px] font-medium inline-flex items-center justify-center gap-1.5 cursor-pointer disabled:opacity-50"
                  >
                    <QrCode size={14} />
                    <span>{appPassLoading ? 'Generating...' : 'Show QR code'}</span>
                  </button>
                </div>
                {#if appPassError}
                  <div class="text-[12px] text-[var(--danger)]">{appPassError}</div>
                {/if}
                {#if createdQr}
                  <div class="pt-2 flex flex-col items-center gap-2.5 border-t border-[var(--border-subtle)]" data-testid="mobile-qr-container">
                    <QrCodeSvg value={createdQr.ncLoginUri} size={172} alt="Nextcloud mobile login QR code" />
                    <span class="text-[11.5px] text-[var(--text-secondary)] text-center">
                      Scan with Nextcloud app for <strong>{createdQr.name}</strong> (shown once)
                    </span>
                    <button
                      type="button"
                      onclick={copyNcUri}
                      class="h-7 px-2.5 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[11.5px] text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer"
                    >
                      {#if qrCopied}<Check size={12} class="text-emerald-500" />{:else}<Copy size={12} />{/if}
                      <span>{qrCopied ? 'Copied nc:// link' : 'Copy nc:// link'}</span>
                    </button>
                  </div>
                {/if}
              </div>

              <!-- Active app passwords -->
              <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
                <div class="px-4 py-2.5 flex items-center justify-between">
                  <span class="text-[12.5px] font-medium text-[var(--text-primary)]">Active app passwords</span>
                  <span class="text-[11.5px] text-[var(--text-tertiary)]">{appPasswords.length}</span>
                </div>
                {#if appPasswords.length === 0}
                  <div class="px-4 py-4 text-[12px] text-[var(--text-tertiary)] text-center">
                    No app passwords yet
                  </div>
                {:else}
                  {#each appPasswords as ap (ap.id)}
                    <div class="px-4 py-2.5 flex items-center justify-between gap-2" data-testid="app-password-row">
                      <div class="min-w-0 flex flex-col">
                        <span class="text-[12.5px] font-medium text-[var(--text-primary)] truncate">{ap.name}</span>
                        <span class="text-[11px] text-[var(--text-tertiary)]">
                          {ap.createdAt ? new Date(ap.createdAt * 1000).toLocaleString() : ''}
                        </span>
                      </div>
                      <button
                        type="button"
                        onclick={() => revokeAppPassword(ap.id)}
                        data-testid="revoke-app-password"
                        class="h-7 px-2.5 rounded-md border border-[var(--border-color)] hover:bg-[var(--danger)]/10 hover:text-[var(--danger)] hover:border-[var(--danger)]/40 text-[11.5px] text-[var(--text-secondary)] inline-flex items-center gap-1 cursor-pointer shrink-0"
                      >
                        <Trash2 size={12} />
                        <span>Revoke</span>
                      </button>
                    </div>
                  {/each}
                {/if}
              </div>
            </div>
          {:else if activeTab === 'appearance'}
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Interface theme</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Select your interface color scheme</span>
                </div>
                <div class="inline-flex rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] p-0.5">
                  <button
                    onclick={() => onSetTheme?.('light')}
                    class="px-3 py-1 rounded-md text-[12px] font-medium cursor-pointer {theme === 'light'
                      ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                  >
                    Light
                  </button>
                  <button
                    onclick={() => onSetTheme?.('dark')}
                    class="px-3 py-1 rounded-md text-[12px] font-medium cursor-pointer {theme === 'dark'
                      ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                  >
                    Dark
                  </button>
                </div>
              </div>
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="min-w-0 flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Accent color</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Highlight color for light and dark themes</span>
                </div>
                <div class="flex items-center gap-1.5 shrink-0">
                  {#each accentPresets as preset}
                    <button
                      onclick={() => onSetAccent?.(preset.id)}
                      title={preset.label}
                      aria-label={preset.label}
                      style="background-color: {preset.hex}"
                      class="w-5 h-5 rounded-full cursor-pointer transition-transform hover:scale-110 {accent === preset.id
                        ? 'ring-2 ring-offset-2 ring-offset-[var(--bg-surface)] ring-[var(--text-primary)]'
                        : 'ring-1 ring-black/10'}"
                    ></button>
                  {/each}
                </div>
              </div>
            </div>
          {:else if activeTab === 'files'}
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Default view</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Choose how files are displayed</span>
                </div>
                <div class="inline-flex rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] p-0.5">
                  <button
                    onclick={() => onSetViewMode?.('list')}
                    class="px-3 py-1 rounded-md text-[12px] font-medium cursor-pointer {viewMode === 'list'
                      ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                  >
                    List
                  </button>
                  <button
                    onclick={() => onSetViewMode?.('grid')}
                    class="px-3 py-1 rounded-md text-[12px] font-medium cursor-pointer {viewMode === 'grid'
                      ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                  >
                    Grid
                  </button>
                </div>
              </div>
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Sort order</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Default sorting for folders and files</span>
                </div>
                <div class="inline-flex rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] p-0.5">
                  {#each [['name', 'Name'], ['date', 'Modified'], ['size', 'Size']] as [val, label]}
                    <button
                      onclick={() => onSetSortBy?.(val)}
                      class="px-2.5 py-1 rounded-md text-[12px] font-medium cursor-pointer {sortBy === val
                        ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                        : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                    >
                      {label}
                    </button>
                  {/each}
                </div>
              </div>
              <div class="px-4 py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Always show checkboxes</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Keep selection checkboxes permanently visible</span>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={alwaysShowChecks}
                  aria-label="Always show checkboxes"
                  onclick={() => onSetAlwaysShowChecks?.(!alwaysShowChecks)}
                  class="relative inline-flex h-5 w-9 shrink-0 rounded-full border border-transparent transition-colors cursor-pointer {alwaysShowChecks ? 'bg-[var(--accent)]' : 'bg-[var(--border-color)]'}"
                >
                  <span class="pointer-events-none inline-block h-4 w-4 rounded-full bg-white shadow transform transition-transform mt-[1px] {alwaysShowChecks ? 'translate-x-[17px]' : 'translate-x-[1px]'}"></span>
                </button>
              </div>
            </div>
          {:else}
            <div class="flex flex-col gap-4">
              <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] p-4 flex flex-col gap-3">
                <div class="flex items-start justify-between gap-3">
                  <div class="flex flex-col gap-1">
                    <div class="flex items-center gap-2">
                      <span class="text-[14px] font-semibold text-[var(--text-primary)]">Rustcloud</span>
                      {#if serverInfo?.appVersion}
                        <span class="text-[11px] font-mono px-2 py-0.5 rounded-full bg-[var(--bg-subtle)] border border-[var(--border-color)] text-[var(--text-secondary)]">
                          v{serverInfo.appVersion}
                        </span>
                      {/if}
                    </div>
                    <p class="text-[12px] text-[var(--text-secondary)] leading-relaxed">
                      Lightweight, fast Nextcloud-compatible cloud server written in Rust. Supports WebDAV, OCS sharing, public links, QR login, system tags, and official desktop/mobile clients.
                    </p>
                  </div>
                </div>
                <div class="flex flex-wrap items-center gap-2 pt-1">
                  <a
                    href={serverInfo?.repoUrl || GITHUB_URL}
                    target="_blank"
                    rel="noopener noreferrer"
                    class="h-8 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-hover)] text-[12px] font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5"
                  >
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                      <path d="M12 0C5.37 0 0 5.37 0 12c0 5.31 3.435 9.795 8.205 11.385.6.105.825-.255.825-.57 0-.285-.015-1.23-.015-2.235-3.015.555-3.795-.735-4.035-1.41-.135-.345-.72-1.41-1.23-1.695-.42-.225-1.02-.78-.015-.795.945-.015 1.62.87 1.845 1.23 1.08 1.815 2.805 1.305 3.495.99.105-.78.42-1.305.765-1.605-2.67-.3-5.46-1.335-5.46-5.925 0-1.305.465-2.385 1.23-3.225-.12-.3-.54-1.53.12-3.18 0 0 1.005-.315 3.3 1.23.96-.27 1.98-.405 3-.405s2.04.135 3 .405c2.295-1.56 3.3-1.23 3.3-1.23.66 1.65.24 2.88.12 3.18.765.84 1.23 1.905 1.23 3.225 0 4.605-2.805 5.625-5.475 5.925.435.375.81 1.095.81 2.22 0 1.605-.015 2.895-.015 3.3 0 .315.225.69.825.57A12.02 12.02 0 0 0 24 12c0-6.63-5.37-12-12-12z"/>
                    </svg>
                    <span>GitHub</span>
                    <ExternalLink size={12} class="text-[var(--text-tertiary)]" />
                  </a>
                  <button
                    type="button"
                    disabled={releaseCheckLoading}
                    onclick={() => checkLatestRelease(true)}
                    class="h-8 px-3 rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[12px] font-medium text-[var(--text-primary)] inline-flex items-center gap-1.5 cursor-pointer disabled:opacity-50"
                  >
                    <RefreshCw size={13} class={releaseCheckLoading ? 'animate-spin' : ''} />
                    <span>{releaseCheckLoading ? 'Checking...' : 'Check for updates'}</span>
                  </button>
                  {#if latestRelease && !releaseCheckLoading}
                    <span class="text-[11.5px] text-[var(--text-secondary)]">
                      {hasUpdate ? `Update available: ${latestRelease.tag}` : `Up to date (${latestRelease.tag})`}
                    </span>
                  {:else if releaseCheckError}
                    <span class="text-[11.5px] text-[var(--text-tertiary)]">{releaseCheckError}</span>
                  {/if}
                </div>
              </div>

              <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
                <div class="px-4 py-2.5 flex items-center justify-between">
                  <span class="text-[12.5px] font-medium text-[var(--text-primary)]">Server information</span>
                  {#if serverInfoLoading}
                    <span class="text-[11.5px] text-[var(--text-tertiary)]">Loading...</span>
                  {/if}
                </div>
                {#if serverInfoError}
                  <div class="px-4 py-3 text-[12px] text-[var(--danger)]">{serverInfoError}</div>
                {:else}
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Backend stack</span>
                    <span class="text-[var(--text-primary)] font-medium">Rust · Axum · SQLite</span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Frontend stack</span>
                    <span class="text-[var(--text-primary)]">Svelte 5 · Vite · Tailwind CSS</span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Nextcloud API compat</span>
                    <span class="font-mono text-[var(--text-primary)]">{serverInfo?.nextcloudCompat || '32.0.0'}</span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Platform</span>
                    <span class="font-mono text-[var(--text-primary)]">
                      {serverInfo ? `${serverInfo.os} / ${serverInfo.arch}` : '—'}
                    </span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Uptime</span>
                    <span class="font-mono text-[var(--text-primary)]">{formatUptime(serverInfo?.uptimeSeconds)}</span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Process memory (RSS)</span>
                    <span class="font-mono text-[var(--text-primary)]">{formatBytes(serverInfo?.memoryRssBytes)}</span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Disk space (free / total)</span>
                    <span class="font-mono text-[var(--text-primary)]">
                      {serverInfo ? `${formatBytes(serverInfo.diskFreeBytes)} / ${formatBytes(serverInfo.diskTotalBytes)}` : '—'}
                    </span>
                  </div>
                  <div class="px-4 py-2.5 flex items-center justify-between gap-4 text-[12.5px]">
                    <span class="text-[var(--text-secondary)]">Indexed items</span>
                    <span class="font-mono text-[var(--text-primary)]">
                      {serverInfo ? `${serverInfo.filesCount} files · ${serverInfo.foldersCount} folders` : '—'}
                    </span>
                  </div>
                {/if}
              </div>
            </div>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
