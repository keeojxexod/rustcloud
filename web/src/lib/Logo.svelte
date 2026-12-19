<script>
  let { size = 28 } = $props();
</script>

<!-- Nextcloud-inspired three-ring cloud with Rust gear/R in the center -->
<svg
  width={size * 1.5}
  height={size}
  viewBox="0 0 120 80"
  fill="none"
  xmlns="http://www.w3.org/2000/svg"
  aria-label="Rustcloud logo"
>
  <!-- Left ring -->
  <circle cx="28" cy="44" r="17" stroke="currentColor" stroke-width="8" />
  <!-- Right ring -->
  <circle cx="92" cy="44" r="17" stroke="currentColor" stroke-width="8" />
  <!-- Center ring -->
  <circle cx="60" cy="40" r="24" fill="var(--bg-header, #ffffff)" stroke="currentColor" stroke-width="9" />
  <!-- Rust-inspired gear + R in the center -->
  <g transform="translate(60, 40)">
    <circle r="13" stroke="currentColor" stroke-width="2.5" stroke-dasharray="3.2 2.2" />
    <text
      x="0"
      y="5.5"
      text-anchor="middle"
      font-family="Georgia, 'Times New Roman', serif"
      font-weight="900"
      font-size="16"
      fill="currentColor"
    >R</text>
  </g>
</svg>
