<script>
  import { onDestroy } from 'svelte';
  import { QrCode, ArrowLeft, RefreshCw } from 'lucide-svelte';
  import Logo from '../lib/Logo.svelte';
  import QrCodeSvg from './ui/QrCode.svelte';

  let { onLogin, onQrApproved, loading = false, error = '' } = $props();
  let username = $state('');
  let password = $state('');

  let registrationEnabled = $state(false);
  let inviteToken = $state('');
  let registerMode = $state(false);
  let regUsername = $state('');
  let regPassword = $state('');
  let regConfirm = $state('');
  let regLoading = $state(false);
  let regError = $state('');

  if (typeof window !== 'undefined') {
    const m = (window.location.hash || '').match(/^#\/register\?invite=([^&]+)/);
    if (m) {
      inviteToken = decodeURIComponent(m[1]);
      registerMode = true;
    } else if (window.location.hash === '#/register') {
      registerMode = true;
    }
    fetch('/api/auth-config')
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => {
        if (d && typeof d.registrationEnabled === 'boolean') {
          registrationEnabled = d.registrationEnabled;
        }
      })
      .catch(() => {});
  }

  async function submitRegister(e) {
    e.preventDefault();
    regError = '';
    const u = regUsername.trim();
    if (u.length < 3 || u.length > 32) {
      regError = 'Username must be 3 to 32 characters';
      return;
    }
    if (regPassword !== regConfirm) {
      regError = 'Passwords do not match';
      return;
    }
    if (regPassword.length < 8 || !/[a-zA-Zа-яА-Я]/.test(regPassword) || !/[0-9\W_]/.test(regPassword)) {
      regError = 'Password must be at least 8 characters with a letter and a digit or symbol';
      return;
    }
    regLoading = true;
    try {
      const res = await fetch('/api/register', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          username: u,
          password: regPassword,
          inviteToken: inviteToken || undefined,
        }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `Registration failed (${res.status})`);
      }
      if (typeof window !== 'undefined' && window.location.hash.startsWith('#/register')) {
        window.history.replaceState(null, '', '#/');
      }
      await onLogin(u, regPassword);
    } catch (err) {
      regError = err.message || 'Registration failed';
    } finally {
      regLoading = false;
    }
  }

  let qrMode = $state(false);
  let qrLoading = $state(false);
  let qrError = $state('');
  let qrData = $state(null); // { token, secret, confirmUrl, expiresIn }
  let pollTimer = null;

  function stopPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  onDestroy(stopPolling);

  async function startQrLogin() {
    stopPolling();
    qrMode = true;
    qrLoading = true;
    qrError = '';
    qrData = null;
    try {
      const res = await fetch('/api/qr-login/start', { method: 'POST' });
      if (!res.ok) throw new Error(`QR start failed (${res.status})`);
      const data = await res.json();
      qrData = data;
      pollTimer = setInterval(async () => {
        if (!qrData) return;
        try {
          const pRes = await fetch('/api/qr-login/poll', {
            method: 'POST',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ token: qrData.token, secret: qrData.secret }),
          });
          if (pRes.status === 404) {
            stopPolling();
            qrError = 'QR code expired. Generate a new one.';
            return;
          }
          if (!pRes.ok) return;
          const pData = await pRes.json();
          if (pData.status === 'approved' && pData.user && pData.token) {
            stopPolling();
            onQrApproved?.(pData.user, pData.token);
          }
        } catch {}
      }, 1500);
    } catch (err) {
      qrError = err.message || 'Failed to start QR login';
    } finally {
      qrLoading = false;
    }
  }

  function exitQrMode() {
    stopPolling();
    qrMode = false;
    qrError = '';
    qrData = null;
  }

  function submit(e) {
    e.preventDefault();
    onLogin(username.trim(), password);
  }
</script>

<div class="min-h-screen w-full flex items-center justify-center bg-[var(--bg-sidebar)] p-6">
  {#if registerMode}
  <form
    onsubmit={submitRegister}
    class="w-full max-w-[340px] bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-xl p-7 shadow-xs flex flex-col gap-3"
  >
    <div class="flex flex-col items-center gap-2 mb-1">
      <div class="text-[var(--accent)]">
        <Logo size={34} />
      </div>
      <h1 class="text-[17px] font-semibold tracking-tight text-[var(--text-primary)]">Create account</h1>
      <p class="text-[12px] text-[var(--text-secondary)] text-center">
        {inviteToken ? 'Complete registration via your invite link' : 'Register a new workspace account'}
      </p>
    </div>

    {#if regError}
      <div class="bg-red-50 text-red-700 border border-red-200 px-3 py-2 rounded-md text-[12px] leading-snug">
        {regError}
      </div>
    {/if}

    <div class="flex flex-col gap-1">
      <label for="reg-user" class="text-[11px] font-medium text-[var(--text-secondary)]">Username</label>
      <input
        id="reg-user"
        type="text"
        placeholder="3–32 chars (letters, digits, _ - .)"
        bind:value={regUsername}
        required
        autocomplete="username"
        class="w-full h-9 px-3 text-[13px] rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] outline-none focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/15 transition"
      />
    </div>

    <div class="flex flex-col gap-1">
      <label for="reg-pass" class="text-[11px] font-medium text-[var(--text-secondary)]">Password</label>
      <input
        id="reg-pass"
        type="password"
        placeholder="Min 8 chars, letter + digit/symbol"
        bind:value={regPassword}
        required
        autocomplete="new-password"
        class="w-full h-9 px-3 text-[13px] rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] outline-none focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/15 transition"
      />
    </div>

    <div class="flex flex-col gap-1">
      <label for="reg-confirm" class="text-[11px] font-medium text-[var(--text-secondary)]">Confirm password</label>
      <input
        id="reg-confirm"
        type="password"
        placeholder="••••••••"
        bind:value={regConfirm}
        required
        autocomplete="new-password"
        class="w-full h-9 px-3 text-[13px] rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] text-[var(--text-primary)] outline-none focus:border-[var(--accent)] focus:ring-2 focus:ring-[var(--accent)]/15 transition"
      />
    </div>

    <button
      type="submit"
      disabled={regLoading}
      class="w-full h-9 mt-2 rounded-md bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)] text-[13px] font-medium transition cursor-pointer disabled:opacity-60"
    >
      {regLoading ? 'Creating...' : 'Create account'}
    </button>

    <button
      type="button"
      onclick={() => { registerMode = false; regError = ''; }}
      class="w-full h-8 rounded-md text-[var(--text-secondary)] hover:text-[var(--text-primary)] text-[12px] font-medium inline-flex items-center justify-center gap-1 cursor-pointer"
    >
      <ArrowLeft size={13} />
      <span>Back to sign in</span>
    </button>
  </form>
  {:else if qrMode}
    <div class="w-full max-w-[340px] bg-[var(--bg-surface)] border border-[var(--border-color)] rounded-xl p-7 shadow-xs flex flex-col items-center gap-3.5" data-testid="qr-login-panel">
      <div class="flex flex-col items-center gap-1.5 text-center">
        <div class="text-[var(--accent)]">
          <Logo size={30} />
        </div>
        <h1 class="text-[17px] font-semibold tracking-tight text-[var(--text-primary)]">Sign in with QR</h1>
        <p class="text-[12px] text-[var(--text-secondary)]">
          Scan with your phone browser where you are already signed in
        </p>
      </div>

      {#if qrError}
        <div class="w-full bg-red-50 text-red-700 border border-red-200 px-3 py-2 rounded-md text-[12px] leading-snug text-center">
          {qrError}
        </div>
      {/if}

      {#if qrLoading}
        <div class="h-[194px] flex items-center justify-center text-[12.5px] text-[var(--text-secondary)]">
          Generating QR code...
        </div>
      {:else if qrData}
        <QrCodeSvg value={qrData.confirmUrl} size={172} alt="Web sign-in QR code" />
        <span class="text-[11px] text-[var(--text-tertiary)] text-center">
          Waiting for confirmation...
        </span>
      {/if}

      <div class="w-full flex items-center gap-2 pt-1">
        <button
          type="button"
          onclick={exitQrMode}
          class="flex-1 h-9 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)] text-[12.5px] font-medium inline-flex items-center justify-center gap-1.5 cursor-pointer"
        >
          <ArrowLeft size={14} />
          <span>Password</span>
        </button>
        <button
          type="button"
          onclick={startQrLogin}
          class="h-9 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-secondary)] text-[12.5px] font-medium inline-flex items-center justify-center gap-1.5 cursor-pointer"
          title="Refresh QR code"
        >
          <RefreshCw size={13} />
          <span>Refresh</span>
        </button>
      </div>
    </div>
  {:else}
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

    {#if onQrApproved}
      <button
        type="button"
        onclick={startQrLogin}
        data-testid="qr-login-open-btn"
        class="w-full h-9 rounded-md border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)] text-[12.5px] font-medium inline-flex items-center justify-center gap-1.5 transition cursor-pointer"
      >
        <QrCode size={14} />
        <span>Sign in with QR code</span>
      </button>
    {/if}

    {#if registrationEnabled}
      <button
        type="button"
        onclick={() => { registerMode = true; regError = ''; }}
        class="w-full h-8 rounded-md text-[var(--accent)] hover:underline text-[12px] font-medium cursor-pointer"
      >
        Create an account
      </button>
    {/if}
  </form>
  {/if}
</div>
