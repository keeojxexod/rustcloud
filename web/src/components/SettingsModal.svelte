<script>
  import { SlidersHorizontal, Paintbrush, FolderCog, Info, X } from 'lucide-svelte';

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
        headers: auth ? (typeof auth === 'string' && auth.startsWith('Basic ') ? { Authorization: auth } : { Authorization: `Basic ${auth}` }) : {},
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
        headers: auth ? (typeof auth === 'string' && auth.startsWith('Basic ') ? { Authorization: auth } : { Authorization: `Basic ${auth}` }) : {},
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

  let activeTab = $state('appearance');
  let dialogEl = $state(null);

  $effect(() => {
    if (open) setTimeout(() => dialogEl?.focus(), 0);
  });

  const navItems = [
    { id: 'general', label: 'General', icon: SlidersHorizontal },
    { id: 'appearance', label: 'Appearance', icon: Paintbrush },
    { id: 'files', label: 'Files', icon: FolderCog },
    { id: 'about', label: 'About', icon: Info },
  ];
</script>

{#if open}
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
      aria-label="Settings"
      class="rc-modal-panel w-full max-w-[820px] h-[540px] max-h-[90vh] bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-2xl overflow-hidden flex flex-col sm:flex-row select-none"
    >
      <!-- Sidebar on desktop, horizontal tab bar on mobile -->
      <nav class="w-full sm:w-[210px] shrink-0 bg-[var(--bg-sidebar)] border-b sm:border-b-0 sm:border-r border-[var(--border-color)] p-2 sm:p-3 flex flex-row sm:flex-col gap-1 sm:gap-0.5 overflow-x-auto sm:overflow-x-visible">
        <div class="hidden sm:block px-2.5 pt-1 pb-2 text-[11px] font-semibold text-[var(--text-tertiary)] uppercase tracking-wide">
          Preferences
        </div>
        {#each navItems as item}
          {@const Icon = item.icon}
          <button
            onclick={() => (activeTab = item.id)}
            class="flex items-center gap-2 sm:gap-2.5 px-2.5 py-1.5 rounded-md text-[12.5px] sm:text-[13px] text-left cursor-pointer transition-colors whitespace-nowrap shrink-0 {activeTab === item.id
              ? 'bg-[var(--bg-active)] text-[var(--text-active)] font-medium'
              : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'}"
          >
            <Icon size={15} class="shrink-0" />
            <span>{item.label}</span>
          </button>
        {/each}
      </nav>

      <!-- Right content pane -->
      <div class="flex-1 min-w-0 flex flex-col overflow-hidden">
        <div class="rc-modal-header justify-between sm:px-7">
          <h2 class="text-[16px] sm:text-[18px] font-semibold text-[var(--text-primary)] tracking-tight">
            {#if activeTab === 'general'}
              General
            {:else if activeTab === 'appearance'}
              Interface and theme
            {:else if activeTab === 'files'}
              Files
            {:else}
              About Rustcloud
            {/if}
          </h2>
          <button
            onclick={onClose}
            title="Close"
            class="rc-dialog-close"
          >
            <X size={16} />
          </button>
        </div>

        <div class="flex-1 overflow-y-auto px-4 sm:px-7 pb-5 sm:pb-7 flex flex-col gap-4">
          {#if activeTab === 'general'}
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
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
                <div class="px-3.5 sm:px-4 py-2 text-[12px] text-[var(--danger)] bg-red-500/5">
                  {avatarError}
                </div>
              {/if}
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Account</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Currently signed in user</span>
                </div>
                <span class="text-[12.5px] font-medium text-[var(--text-primary)] px-2.5 py-1 rounded-md bg-[var(--bg-subtle)] border border-[var(--border-color)]">
                  {user}
                </span>
              </div>
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Language</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Interface display language</span>
                </div>
                <span class="text-[12.5px] text-[var(--text-secondary)]">English</span>
              </div>
            </div>
          {:else if activeTab === 'appearance'}
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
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
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Accent color</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Choose a highlight color for light and dark themes</span>
                </div>
                <div class="flex items-center gap-2">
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
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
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
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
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
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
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
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Application</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Lightweight Nextcloud-compatible server</span>
                </div>
                <span class="text-[12.5px] font-medium text-[var(--text-primary)]">Rustcloud</span>
              </div>
              <div class="px-3.5 sm:px-4 py-3 sm:py-3.5 flex flex-col sm:flex-row sm:items-center justify-between gap-2.5 sm:gap-4">
                <div class="flex flex-col gap-0.5">
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Frontend</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Web interface engine</span>
                </div>
                <span class="text-[12.5px] text-[var(--text-secondary)]">Svelte 5 + Vite + Tailwind CSS</span>
              </div>
            </div>
          {/if}
        </div>
      </div>
    </div>
  </div>
{/if}
