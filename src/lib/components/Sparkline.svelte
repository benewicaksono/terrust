<script lang="ts">
  // A small area chart of recent values (0..max).
  let { values, max = 100, color = "var(--accent)", height = 44 }: { values: number[]; max?: number; color?: string; height?: number } = $props();

  const W = 200;
  const points = $derived.by(() => {
    if (values.length < 2) return "";
    const top = Math.max(max, ...values, 1);
    const step = W / (values.length - 1);
    return values.map((v, i) => `${(i * step).toFixed(1)},${(height - (v / top) * (height - 2) - 1).toFixed(1)}`).join(" ");
  });
</script>

<svg viewBox="0 0 {W} {height}" preserveAspectRatio="none" style:height="{height}px" aria-hidden="true">
  {#if points}
    <polygon points="0,{height} {points} {W},{height}" fill={color} fill-opacity="0.16" />
    <polyline points={points} fill="none" stroke={color} stroke-width="1.5" vector-effect="non-scaling-stroke" stroke-linejoin="round" />
  {/if}
</svg>

<style>
  svg {
    display: block;
    width: 100%;
  }
</style>
