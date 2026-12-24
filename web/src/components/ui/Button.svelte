<script>
  /**
   * Unified button primitive with consistent sizes, hover feedback, and press scale.
   * Variants: 'primary' | 'secondary' | 'ghost' | 'icon' | 'danger' | 'accent-pill-primary' | 'accent-pill-ghost'
   */
  let {
    variant = 'secondary',
    size = 'sm', // 'xs' (26px) | 'sm' (28px) | 'md' (32px)
    href = undefined,
    type = 'button',
    class: extraClass = '',
    children,
    ...rest
  } = $props();

  const sizeMap = {
    xs: 'h-[26px] text-[12px]',
    sm: 'h-[28px] text-[12.5px]',
    md: 'h-[32px] text-[13px]',
  };

  const variantMap = {
    primary: 'px-3 rounded-[6px] font-medium bg-[var(--accent)] hover:bg-[var(--accent-hover)] text-[var(--accent-on-solid)]',
    secondary: 'px-2.5 rounded-[6px] font-medium border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--bg-hover)] text-[var(--text-primary)]',
    ghost: 'px-2.5 rounded-[6px] font-medium bg-transparent hover:bg-[var(--bg-hover)] text-[var(--text-primary)]',
    icon: 'w-[28px] rounded-[6px] border border-[var(--border-color)] bg-[var(--bg-surface)] hover:bg-[var(--accent-soft)] hover:border-[var(--accent)] hover:text-[var(--accent)] text-[var(--text-primary)]',
    danger: 'px-2.5 rounded-[6px] font-medium text-[var(--danger)] hover:bg-[var(--danger-hover-bg)]',
    'accent-pill-primary': 'px-3 rounded-[6px] font-medium bg-white text-[var(--accent)] hover:bg-white/90 shadow-sm',
    'accent-pill-ghost': 'px-2.5 rounded-[6px] font-medium text-white hover:bg-white/20',
  };

  let cls = $derived(
    `inline-flex items-center justify-center gap-1.5 cursor-pointer active:scale-[0.97] transition-all disabled:opacity-50 disabled:pointer-events-none select-none shrink-0 ${sizeMap[size] || sizeMap.sm} ${variantMap[variant] || variantMap.secondary} ${extraClass}`
  );
</script>

{#if href}
  <a {href} class={cls} {...rest}>
    {@render children?.()}
  </a>
{:else}
  <button {type} class={cls} {...rest}>
    {@render children?.()}
  </button>
{/if}
