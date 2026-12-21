<script>
  import Logo from '../lib/Logo.svelte';

  let { onLogin, loading = false, error = '' } = $props();
  let username = $state('');
  let password = $state('');

  function submit(e) {
    e.preventDefault();
    onLogin(username.trim(), password);
  }
</script>

<div class="min-h-screen w-full flex items-center justify-center bg-[var(--bg-sidebar)] p-6">
  <form
    onsubmit={submit}
    class="w-full max-w-[340px] bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-xl p-7 shadow-xs flex flex-col gap-3"
  >
    <div class="flex flex-col items-center gap-2 mb-2">
      <div class="text-[var(--accent)]">
        <Logo size={34} />
      </div>
      <h1 class="text-[17px] font-semibold tracking-tight text-[var(--text-primary)]">Rustcloud</h1>
      <p class="text-[12px] text-[var(--text-secondary)]">Sign in to your workspace</p>
    </div>

    {#if error}
      <div class="bg-red-50 text-red-700 border border-red-200 px-3 py-2 rounded-md text-[12px] leading-snug">
        {error}
      </div>
    {/if}

    <div class="flex flex-col gap-1">
      <label for="login-user" class="text-[11px] font-medium text-[var(--text-secondary)]">Username</label>
      <input
        id="login-user"
        type="text"
        placeholder="e.g. demo"
        bind:value={username}
        required
        autocomplete="username"
        class="w-full h-9 px-3 text-[13px] rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] outline-none focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/15 transition"
      />
    </div>

    <div class="flex flex-col gap-1">
      <label for="login-pass" class="text-[11px] font-medium text-[var(--text-secondary)]">Password</label>
      <input
        id="login-pass"
        type="password"
        placeholder="••••••••"
        bind:value={password}
        required
        autocomplete="current-password"
        class="w-full h-9 px-3 text-[13px] rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] outline-none focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/15 transition"
      />
    </div>

    <button
      type="submit"
      disabled={loading}
      class="w-full h-9 mt-2 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[13px] font-medium transition cursor-pointer disabled:opacity-60"
    >
      {loading ? 'Signing in...' : 'Sign in'}
    </button>
  </form>
</div>
