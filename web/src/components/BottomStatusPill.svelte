<script>
  import { LoaderCircle, Check, AlertCircle, X } from 'lucide-svelte';

  let {
    open = false,
    status = 'active', // 'active' | 'done' | 'error'
    text = '',
    percent = 0,
    onClose,
  } = $props();
</script>

{#if open}
  <div class="pointer-events-none absolute bottom-5 left-1/2 -translate-x-1/2 z-40 px-3">
    <div
      class="rc-sel-bar pointer-events-auto relative overflow-hidden flex items-center gap-2.5 p-1.5 whitespace-nowrap"
      style="background: var(--accent); color: var(--accent-on-solid); border-radius: 9999px; border: none; box-shadow: 0 10px 28px -4px color-mix(in srgb, var(--accent) 45%, transparent), 0 4px 10px rgba(0, 0, 0, 0.14);"
      data-testid="bottom-status-pill"
      role="status"
      aria-live="polite"
    >
      {#if status === 'active' && percent > 0}
        <div
          class="pointer-events-none absolute inset-y-0 left-0 overflow-hidden bg-white/15 transition-[width] duration-150"
          style="width: {Math.min(100, Math.max(0, percent))}%"
          data-testid="bottom-status-fill"
          aria-hidden="true"
        >
          <div class="rc-pill-sheen absolute inset-0"></div>
        </div>
      {/if}

      <span class="relative z-10 w-6 h-6 rounded-full inline-flex items-center justify-center shrink-0" data-testid="bottom-status-icon">
        {#if status === 'error'}
          <span class="w-6 h-6 rounded-full bg-white text-[var(--danger)] inline-flex items-center justify-center shadow-xs">
            <AlertCircle size={15} strokeWidth={2.25} />
          </span>
        {:else if status === 'done'}
          <span class="w-6 h-6 rounded-full bg-white/20 text-white inline-flex items-center justify-center">
            <Check size={14} strokeWidth={2.5} />
          </span>
        {:else}
          <LoaderCircle size={16} strokeWidth={2.25} class="animate-spin text-white" />
        {/if}
      </span>

      <span class="relative z-10 text-white text-[12.5px] font-medium whitespace-nowrap" data-testid="bottom-status-text">
        {text}
      </span>

      <button
        type="button"
        onclick={onClose}
        title={status === 'active' ? 'Cancel' : 'Close'}
        aria-label={status === 'active' ? 'Cancel' : 'Close'}
        data-testid="bottom-status-close"
        class="rc-status-close relative z-30 w-6 h-6 flex items-center justify-center rounded-full text-white/90 hover:bg-white/20 hover:text-white cursor-pointer shrink-0"
      >
        <X size={14} strokeWidth={2.25} />
      </button>
    </div>
  </div>
{/if}

<style>
  @keyframes rc-pill-sweep {
    0% {
      transform: translateX(-120%) skewX(-20deg);
      opacity: 0.35;
    }
    50% {
      opacity: 0.85;
    }
    100% {
      transform: translateX(220%) skewX(-20deg);
      opacity: 0.35;
    }
  }

  .rc-pill-sheen::before {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: 45%;
    background: linear-gradient(
      90deg,
      rgba(255, 255, 255, 0) 0%,
      rgba(255, 255, 255, 0.32) 50%,
      rgba(255, 255, 255, 0) 100%
    );
    animation: rc-pill-sweep 1.5s ease-in-out infinite;
  }

  button.rc-status-close {
    transition: background-color 120ms ease, color 120ms ease, scale 100ms ease;
  }
  button.rc-status-close:not(:disabled):active {
    scale: 0.9;
  }
</style>
