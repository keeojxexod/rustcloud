<script>
  import { X } from 'lucide-svelte';

  let {
    open = false,
    title = 'Are you sure?',
    message = '',
    confirmLabel = 'Confirm',
    cancelLabel = 'Cancel',
    danger = false,
    loading = false,
    onConfirm,
    onClose,
  } = $props();

  let cancelButton = $state(null);

  $effect(() => {
    if (open) {
      setTimeout(() => cancelButton?.focus(), 0);
    }
  });

  function handleKeydown(event) {
    if (!open) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      if (!loading) onClose?.();
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="rc-modal-overlay fixed inset-0 z-[100] flex items-center justify-center p-4"
    onclick={() => !loading && onClose?.()}
  >
    <div
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-labelledby="confirm-dialog-title"
      aria-describedby="confirm-dialog-message"
      class="rc-modal-panel w-full max-w-[420px] border border-[var(--border-color)] bg-[var(--bg-surface)] shadow-2xl text-left select-none overflow-hidden"
      onclick={(event) => event.stopPropagation()}
    >
      <div class="rc-modal-header justify-between">
        <h2 id="confirm-dialog-title" class="text-[16px] font-semibold text-[var(--text-primary)]">{title}</h2>
        <button
          type="button"
          title="Close"
          aria-label="Close"
          disabled={loading}
          onclick={onClose}
          class="p-1 rounded-md text-[var(--text-secondary)] hover:bg-[var(--bg-active)] disabled:opacity-50 cursor-pointer"
        >
          <X size={16} />
        </button>
      </div>
      <p id="confirm-dialog-message" class="px-4 pt-4 text-[13px] leading-5 text-[var(--text-secondary)] whitespace-pre-line">{message}</p>
      <div class="px-4 pb-4 pt-5 flex justify-end gap-2">
        <button
          type="button"
          bind:this={cancelButton}
          disabled={loading}
          onclick={onClose}
          class="h-8 px-3 rounded-md border border-[var(--border-color)] bg-[var(--bg-subtle)] hover:bg-[var(--bg-active)] text-[12.5px] font-medium text-[var(--text-primary)] disabled:opacity-50 cursor-pointer"
        >
          {cancelLabel}
        </button>
        <button
          type="button"
          disabled={loading}
          onclick={onConfirm}
          class="h-8 px-3 rounded-md {danger ? 'bg-[var(--danger)] hover:bg-red-700 text-white' : 'bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)]'} text-[12.5px] font-medium disabled:opacity-50 cursor-pointer"
        >
          {loading ? 'Working…' : confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}
