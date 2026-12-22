<script lang="ts">
  /**
   * Progress bar that screen readers can follow. `value` is 0..1, or `null` while the total is not
   * known yet (the bar then shows a moving segment instead of an empty track).
   */
  let {
    value,
    label,
    text,
    big = false,
  }: {
    value: number | null;
    /** What is progressing, e.g. the stage name. */
    label: string;
    /** Spoken value, e.g. "14.169 / 24.120 tệp". */
    text?: string;
    big?: boolean;
  } = $props();

  const pct = $derived(value == null ? null : Math.min(100, Math.max(0, value * 100)));
</script>

<div
  class="progress"
  class:big
  class:indeterminate={pct == null}
  role="progressbar"
  aria-label={label}
  aria-valuemin={0}
  aria-valuemax={100}
  aria-valuenow={pct == null ? undefined : Math.round(pct)}
  aria-valuetext={text}
>
  <div style="width: {pct ?? 0}%"></div>
</div>

<style>
  .big {
    height: 10px;
    margin: 12px 0 8px;
  }
</style>
