<script>
  import QRCode from 'qrcode';

  let {
    value = '',
    size = 172,
    alt = 'QR code',
  } = $props();

  let svgHtml = $state('');

  $effect(() => {
    const val = value;
    const w = size;
    if (!val) {
      svgHtml = '';
      return;
    }
    let cancelled = false;
    QRCode.toString(val, {
      type: 'svg',
      margin: 1,
      width: w,
      color: { dark: '#111111', light: '#ffffff' },
    })
      .then((svg) => {
        if (!cancelled) svgHtml = svg;
      })
      .catch(() => {
        if (!cancelled) svgHtml = '';
      });
    return () => {
      cancelled = true;
    };
  });
</script>

{#if svgHtml}
  <div
    class="inline-flex items-center justify-center rounded-xl bg-white p-2.5 border border-[var(--border-color)] shadow-xs"
    role="img"
    aria-label={alt}
    data-testid="qr-code-svg"
  >
    {@html svgHtml}
  </div>
{/if}
