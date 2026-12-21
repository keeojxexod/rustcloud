<script>
  import { onMount, tick } from 'svelte';

  const INTERACTIVE = 'button, a[href], input, select, textarea, [role="button"], [role="link"], [role="switch"], [tabindex]:not([tabindex="-1"])';
  const SHOW_DELAY = 400;
  const OBVIOUS_LABELS = new Set(['close', 'delete', 'clear', 'more actions']);

  let visible = $state(false);
  let text = $state('');
  let x = $state(0);
  let y = $state(0);
  let above = $state(true);
  let tooltipEl = $state(null);
  let activeTarget = null;
  let pendingTarget = null;
  let showTimer = null;

  function normalize(value) {
    return value?.replace(/\s+/g, ' ').trim() || '';
  }

  function readLabel(element) {
    const title = element.getAttribute('title');
    if (title) {
      element.setAttribute('data-tooltip', title);
      element.removeAttribute('title');
      if (element.matches(INTERACTIVE) && !normalize(element.textContent) && !element.hasAttribute('aria-label')) {
        element.setAttribute('aria-label', title);
      }
    }

    const label = normalize(element.getAttribute('data-tooltip') || element.getAttribute('aria-label'));
    if (!label || !element.matches(INTERACTIVE) || element.getAttribute('data-tooltip') === 'off') return '';
    if (OBVIOUS_LABELS.has(label.toLocaleLowerCase())) return '';

    // A visible caption already explains the control; repeating it is noise.
    const visibleText = normalize(element.textContent);
    if (visibleText && visibleText.toLocaleLowerCase() === label.toLocaleLowerCase()) return '';
    return label.slice(0, 160);
  }

  function convertTitles(root) {
    if (!(root instanceof Element)) return;
    if (root.hasAttribute('title')) readLabel(root);
    root.querySelectorAll('[title]').forEach((element) => readLabel(element));
  }

  function eventTarget(event) {
    if (!(event.target instanceof Element)) return null;
    return event.target.closest('[data-tooltip]') || event.target.closest(INTERACTIVE);
  }

  function cancelPending() {
    if (showTimer) clearTimeout(showTimer);
    showTimer = null;
    pendingTarget = null;
  }

  function position(target) {
    if (!visible || activeTarget !== target) return;
    const rect = target.getBoundingClientRect();
    const width = tooltipEl?.getBoundingClientRect().width || 160;
    const maxLeft = Math.max(8, window.innerWidth - width - 8);
    x = Math.max(8, Math.min(maxLeft, rect.left + rect.width / 2 - width / 2));
    above = rect.top >= 44;
    y = above ? rect.top - 8 : rect.bottom + 8;
  }

  function show(event) {
    const target = eventTarget(event);
    if (!target) {
      hide();
      return;
    }
    if (target === activeTarget || target === pendingTarget) return;

    cancelPending();
    if (!readLabel(target)) {
      hide();
      return;
    }

    pendingTarget = target;
    const delay = event.type === 'focusin' ? 0 : SHOW_DELAY;
    showTimer = setTimeout(() => {
      showTimer = null;
      if (pendingTarget !== target) return;
      const label = readLabel(target);
      pendingTarget = null;
      if (!label) {
        hide();
        return;
      }
      activeTarget = target;
      text = label;
      visible = true;
      tick().then(() => position(target));
    }, delay);
  }

  function hide(event) {
    const related = event?.relatedTarget;
    if (related instanceof Node && (activeTarget?.contains(related) || pendingTarget?.contains(related))) return;
    visible = false;
    activeTarget = null;
    cancelPending();
  }

  onMount(() => {
    convertTitles(document.body);
    const observer = new MutationObserver((records) => {
      for (const record of records) {
        if (record.type === 'attributes') {
          if (record.target.hasAttribute('title')) readLabel(record.target);
        } else {
          record.addedNodes.forEach((node) => convertTitles(node));
        }
      }
    });
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['title'],
    });

    const onOver = (event) => show(event);
    const onOut = (event) => hide(event);
    const onDown = () => hide();
    const onScroll = () => hide();
    window.addEventListener('pointerover', onOver);
    window.addEventListener('pointerout', onOut);
    window.addEventListener('focusin', onOver);
    window.addEventListener('focusout', onOut);
    window.addEventListener('pointerdown', onDown);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onDown);

    return () => {
      cancelPending();
      observer.disconnect();
      window.removeEventListener('pointerover', onOver);
      window.removeEventListener('pointerout', onOut);
      window.removeEventListener('focusin', onOver);
      window.removeEventListener('focusout', onOut);
      window.removeEventListener('pointerdown', onDown);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onDown);
    };
  });
</script>

{#if visible}
  <div
    bind:this={tooltipEl}
    role="tooltip"
    class="rc-tooltip"
    style="left: {x}px; top: {y}px; transform: {above ? 'translateY(-100%)' : 'translateY(0)'};"
  >{text}</div>
{/if}

<style>
  .rc-tooltip {
    position: fixed;
    z-index: 1000;
    width: max-content;
    max-width: min(280px, calc(100vw - 16px));
    padding: 6px 9px;
    border: 1px solid var(--accent-border);
    border-radius: 6px;
    background: var(--accent);
    color: var(--accent-on-solid);
    box-shadow: 0 5px 16px color-mix(in srgb, var(--accent) 28%, transparent);
    font-size: 11.5px;
    font-weight: 500;
    line-height: 1.35;
    text-align: center;
    pointer-events: none;
  }
</style>
