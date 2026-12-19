<script>
  import {
    Menu,
    Plus,
    ChevronDown,
    FolderPlus,
    Upload,
    Search,
    Sun,
    Moon,
    Palette,
    Sparkles,
    Settings,
    LogOut,
  } from 'lucide-svelte';
  import Logo from '../lib/Logo.svelte';

  let {
    user,
    skin,
    theme,
    newMenuOpen = $bindable(false),
    userMenuOpen = $bindable(false),
    onOpenMobileMenu,
    onOpenSearch,
    onCreateFolder,
    onUploadFiles,
    onToggleTheme,
    onToggleSkin,
    onOpenSettings,
    onLogout,
  } = $props();
</script>

<header class="h-[46px] w-full shrink-0 bg-[var(--bg-header)] text-[var(--text-header)] border-b border-[var(--border-color)] flex items-center justify-between pr-3 sm:pr-4 pl-3 md:pl-0 gap-3 select-none z-30">
  <!-- Left: Mobile menu + Brand + New (matches Sidebar width 224px on desktop) -->
  <div class="flex items-center gap-2 shrink-0 md:w-[224px] md:px-3">
    <button
      onclick={onOpenMobileMenu}
      title="Open menu"
      class="p-1.5 rounded-md hover:bg-black/5 md:hidden cursor-pointer shrink-0"
    >
      <Menu size={17} />
    </button>

    <div class="hidden md:flex items-center gap-2 shrink-0">
      <div class="text-[var(--accent)]">
        <Logo size={18} />
      </div>
      <span class="text-[13.5px] font-semibold tracking-tight">Rustcloud</span>
    </div>

    <div class="relative new-btn-wrap shrink-0 md:ml-auto">
      <button
        onclick={() => (newMenuOpen = !newMenuOpen)}
        title="Create or upload"
        class="h-[26px] inline-flex items-center gap-1 px-2.5 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-white text-[12px] font-medium cursor-pointer"
      >
        <Plus size={13} />
        <span>New</span>
        <ChevronDown size={11} class="opacity-80" />
      </button>
      {#if newMenuOpen}
        <div class="absolute left-0 top-[33px] w-44 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5">
          <button
            onclick={onCreateFolder}
            class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
          >
            <FolderPlus size={14} class="text-[var(--text-secondary)]" />
            <span>New folder</span>
          </button>
          <label class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer">
            <Upload size={14} class="text-[var(--text-secondary)]" />
            <span>Upload files</span>
            <input type="file" multiple hidden onchange={(e) => onUploadFiles(e.target.files)} />
          </label>
        </div>
      {/if}
    </div>
  </div>

  <!-- Right: Search icon button + User Profile Avatar -->
  <div class="flex items-center justify-end gap-2 shrink-0 relative avatar-wrap">
    <button
      onclick={onOpenSearch}
      title="Search (Ctrl+K)"
      aria-label="Search"
      class="rc-menu-item w-7 h-7 rounded-md flex items-center justify-center text-[var(--text-header)] hover:bg-[var(--bg-active)] transition-colors cursor-pointer"
    >
      <Search size={16} />
    </button>
    <button
      onclick={() => (userMenuOpen = !userMenuOpen)}
      title={user}
      class="w-7 h-7 rounded-full bg-[var(--accent)] text-white flex items-center justify-center text-[11px] font-semibold cursor-pointer hover:opacity-90 ring-1 ring-black/10"
    >
      {user.slice(0, 2).toUpperCase()}
    </button>
    {#if userMenuOpen}
      <div class="absolute right-0 top-[36px] w-56 bg-[var(--bg-surface)] text-[var(--text-primary)] border border-[var(--border-color)] rounded-lg shadow-xl p-1 z-50 flex flex-col gap-0.5">
        <div class="px-2.5 py-1.5 text-[11px] text-[var(--text-secondary)] border-b border-[var(--border-subtle)] mb-1">
          Signed in as <strong class="text-[var(--text-primary)] font-medium">{user}</strong>
        </div>
        <button
          onclick={onOpenSettings}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          <Settings size={14} class="text-[var(--text-secondary)]" />
          <span>Settings</span>
        </button>
        <button
          onclick={onToggleTheme}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          {#if theme === 'dark'}
            <Sun size={14} class="text-[var(--text-secondary)]" />
            <span>Light theme</span>
          {:else}
            <Moon size={14} class="text-[var(--text-secondary)]" />
            <span>Dark theme</span>
          {/if}
        </button>
        <button
          onclick={onToggleSkin}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          {#if skin === 'modern'}
            <Palette size={14} class="text-[var(--text-secondary)]" />
            <span>Switch to Classic skin</span>
          {:else}
            <Sparkles size={14} class="text-[var(--text-secondary)]" />
            <span>Switch to Modern skin</span>
          {/if}
        </button>
        <div class="border-t border-[var(--border-subtle)] my-1"></div>
        <button
          onclick={onLogout}
          class="rc-menu-item flex items-center gap-2 px-2.5 py-1.5 rounded-md text-[12.5px] text-[var(--danger)] hover:bg-[var(--bg-active)] text-left cursor-pointer"
        >
          <LogOut size={14} />
          <span>Sign out</span>
        </button>
      </div>
    {/if}
  </div>
</header>
