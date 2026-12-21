<script>
  let {
    scrollContainer = null,
    active = false,
    zIndex = 30,
    trackContainer = null,
  } = $props();

  let track = $state({ left: 0, top: 0, height: 0, thumbTop: 0, thumbHeight: 0, visible: false });
  let frame = 0;

  function measure() {
    const el = scrollContainer;
    if (!el) {
      track = { left: 0, top: 0, height: 0, thumbTop: 0, thumbHeight: 0, visible: false };
      return;
    }
    const scrollRect = el.getBoundingClientRect();
    const trackRect = (trackContainer || el).getBoundingClientRect();
    const maxScroll = Math.max(0, el.scrollHeight - el.clientHeight);
    const visible = maxScroll > 1 && el.clientHeight > 0;
    const thumbHeight = visible
      ? Math.max(24, el.clientHeight * (el.clientHeight / el.scrollHeight))
      : 0;
    const maxThumbTop = Math.max(0, el.clientHeight - thumbHeight);
    const thumbTop = visible && maxScroll > 0
      ? (el.scrollTop / maxScroll) * maxThumbTop
      : 0;
    track = {
      left: trackRect.right - 6,
      top: scrollRect.top,
      height: el.clientHeight,
      thumbTop,
      thumbHeight,
      visible,
    };
  }

  function scheduleMeasure() {
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      measure();
    });
  }

  $effect(() => {
    const el = scrollContainer;
    if (!el) return;
    measure();
    el.addEventListener('scroll', scheduleMeasure, { passive: true });
    const resizeObserver = new ResizeObserver(scheduleMeasure);
    resizeObserver.observe(el);
    if (trackContainer && trackContainer !== el) resizeObserver.observe(trackContainer);
    if (el.firstElementChild) resizeObserver.observe(el.firstElementChild);
    const mutationObserver = new MutationObserver(scheduleMeasure);
    mutationObserver.observe(el, { childList: true, subtree: true });
    window.addEventListener('resize', scheduleMeasure);
    window.addEventListener('scroll', scheduleMeasure, true);
    return () => {
      el.removeEventListener('scroll', scheduleMeasure);
      resizeObserver.disconnect();
      mutationObserver.disconnect();
      window.removeEventListener('resize', scheduleMeasure);
      window.removeEventListener('scroll', scheduleMeasure, true);
      if (frame) cancelAnimationFrame(frame);
      frame = 0;
    };
  });

  $effect(() => {
    active;
    measure();
  });
</script>

<div
  class="rc-auto-scrollbar {track.visible && active ? 'visible' : ''}"
  style="left:{track.left}px;top:{track.top}px;height:{track.height}px;z-index:{zIndex};"
  aria-hidden="true"
>
  <div
    class="rc-auto-scrollbar-thumb"
    style="top:{track.thumbTop}px;height:{track.thumbHeight}px;"
  ></div>
</div>

<style>
  .rc-auto-scrollbar {
    position: fixed;
    width: 6px;
    pointer-events: none;
    opacity: 0;
    transition: opacity 140ms ease;
  }
  .rc-auto-scrollbar.visible {
    opacity: 1;
  }
  .rc-auto-scrollbar-thumb {
    position: absolute;
    left: 0;
    width: 100%;
    border-radius: 9999px;
    background: color-mix(in srgb, var(--text-tertiary) 65%, transparent);
  }
</style>
