<script>
  import { SlidersHorizontal, Paintbrush, FolderCog, Info, X } from 'lucide-svelte';

  let {
    open = false,
    user = '',
    theme = 'light',
    skin = 'modern',
    accent = 'bronze',
    viewMode = 'list',
    sortBy = 'name',
    alwaysShowChecks = false,
    onSetTheme,
    onSetSkin,
    onSetAccent,
    onSetViewMode,
    onSetSortBy,
    onSetAlwaysShowChecks,
    onClose,
  } = $props();

  const accentPresets = [
    { id: 'bronze', label: 'Bronze', hex: '#B4540A' },
    { id: 'honey', label: 'Honey', hex: '#9F6200' },
    { id: 'terracotta', label: 'Terracotta', hex: '#B5382A' },
    { id: 'rose', label: 'Rose', hex: '#B8326A' },
    { id: 'plum', label: 'Plum', hex: '#7B3FB5' },
    { id: 'indigo', label: 'Indigo', hex: '#4B4FD1' },
    { id: 'blue', label: 'Blue', hex: '#1F5FBF' },
    { id: 'cyan', label: 'Cyan', hex: '#0B6E8A' },
    { id: 'teal', label: 'Teal', hex: '#0F766E' },
    { id: 'emerald', label: 'Emerald', hex: '#1F6B4A' },
    { id: 'olive', label: 'Olive', hex: '#5F6B1E' },
    { id: 'graphite', label: 'Graphite', hex: '#2B2926' },
  ];

  let activeTab = $state('appearance');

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
    class="fixed inset-0 z-[80] bg-black/40 backdrop-blur-[1px] flex items-center justify-center p-4"
  >
    <div
      onclick={(e) => e.stopPropagation()}
      role="dialog"
      aria-modal="true"
      aria-label="Settings"
      class="w-full max-w-[820px] h-[540px] max-h-[90vh] rounded-2xl bg-[var(--bg-surface)] border border-[var(--border-color)] shadow-2xl overflow-hidden flex flex-col sm:flex-row select-none"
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
        <div class="px-4 sm:px-7 pt-4 sm:pt-5 pb-3 flex items-center justify-between shrink-0">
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
            class="p-1.5 rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-active)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <X size={16} />
          </button>
        </div>

        <div class="flex-1 overflow-y-auto px-4 sm:px-7 pb-5 sm:pb-7 flex flex-col gap-4">
          {#if activeTab === 'general'}
            <div class="rounded-xl border border-[var(--border-color)] bg-[var(--bg-surface)] divide-y divide-[var(--border-subtle)]">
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
                  <span class="text-[13px] font-medium text-[var(--text-primary)]">Skin</span>
                  <span class="text-[12px] text-[var(--text-secondary)]">Switch between Modern and Classic styling</span>
                </div>
                <div class="inline-flex rounded-lg border border-[var(--border-color)] bg-[var(--bg-subtle)] p-0.5">
                  <button
                    onclick={() => onSetSkin?.('modern')}
                    class="px-3 py-1 rounded-md text-[12px] font-medium cursor-pointer {skin === 'modern'
                      ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                  >
                    Modern
                  </button>
                  <button
                    onclick={() => onSetSkin?.('classic')}
                    class="px-3 py-1 rounded-md text-[12px] font-medium cursor-pointer {skin === 'classic'
                      ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-xs'
                      : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'}"
                  >
                    Classic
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
