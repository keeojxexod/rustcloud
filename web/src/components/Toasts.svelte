<script>
  import { CheckCircle2, AlertCircle, Info, X } from 'lucide-svelte';

  let { toasts = [], onDismiss } = $props();
</script>

{#if toasts.length > 0}
  <div class="fixed bottom-4 right-4 z-[60] flex flex-col gap-2 max-w-xs w-full pointer-events-none">
    {#each toasts as t (t.id)}
      <div
        class="pointer-events-auto flex items-start gap-2.5 px-3 py-2.5 rounded-lg border shadow-lg text-[12.5px] bg-[var(--bg-surface)] text-[var(--text-primary)] {t.type === 'error'
          ? 'border-red-500/40'
          : t.type === 'success'
            ? 'border-emerald-500/40'
            : 'border-[var(--border-color)]'}"
      >
        {#if t.type === 'error'}
          <AlertCircle size={15} class="text-[var(--danger)] shrink-0 mt-0.5" />
        {:else if t.type === 'success'}
          <CheckCircle2 size={15} class="text-emerald-500 shrink-0 mt-0.5" />
        {:else}
          <Info size={15} class="text-[var(--accent)] shrink-0 mt-0.5" />
        {/if}
        <span class="flex-1 leading-snug">{t.message}</span>
        {#if t.actionLabel && t.onAction}
          <button
            onclick={() => { t.onAction(); onDismiss(t.id); }}
            class="px-2 py-0.5 rounded bg-[var(--accent-soft)] text-[var(--accent)] font-semibold text-[11.5px] hover:opacity-85 cursor-pointer shrink-0"
          >
            {t.actionLabel}
          </button>
        {/if}
        <button
          onclick={() => onDismiss(t.id)}
          class="text-[var(--text-tertiary)] hover:text-[var(--text-primary)] cursor-pointer shrink-0"
        >
          <X size={13} />
        </button>
      </div>
    {/each}
  </div>
{/if}
