<script lang="ts">
  import { mdiAlertOutline, mdiHarddiskRemove, mdiMagnify, mdiRefresh, mdiStop, mdiStopCircleOutline } from '@mdi/js';
  import type { Snippet } from 'svelte';
  import Icon from '../components/Icon.svelte';
  import Progress from '../components/Progress.svelte';
  import { t } from '../i18n';
  import { cleanup } from '../stores/cleanup.svelte';
  import { jobs } from '../stores/jobs.svelte';
  import type { ScanTool, Similarity } from '../types';
  import { formatShortDateTime } from '../utils/date';

  /** Scan controls and progress of one tool. `options` renders extra choices next to the scan button. */
  let {
    tool,
    similarity,
    options,
  }: {
    tool: ScanTool;
    similarity?: Similarity;
    options?: Snippet;
  } = $props();

  let starting = $state(false);
  let stopping = $state(false);

  const status = $derived(cleanup.status);
  const running = $derived(cleanup.runningTool === tool);
  const other = $derived(cleanup.runningTool && cleanup.runningTool !== tool ? cleanup.runningTool : null);
  const finishedAt = $derived(status?.finishedAt?.[tool] ?? null);
  /** The offline count belongs to the run the status describes. */
  const skipped = $derived(status && status.tool === tool ? status.skippedOffline : 0);
  /** Set when the last run of this tool was stopped or hit errors. */
  const outcome = $derived(cleanup.outcome(tool));

  $effect(() => {
    if (!running) stopping = false;
  });

  async function start() {
    starting = true;
    await cleanup.start(tool, similarity);
    starting = false;
  }

  async function stop() {
    stopping = true;
    await cleanup.stop();
  }
</script>

{#if cleanup.loadError}
  <div class="notice danger">
    <Icon path={mdiAlertOutline} size={18} />
    <div class="selectable grow"><strong>{t.cleanup.statusError}</strong><br />{cleanup.loadError}</div>
    <button class="btn" onclick={() => cleanup.refresh()}><Icon path={mdiRefresh} size={18} />{t.common.retry}</button>
  </div>
{:else if running && status}
  <section class="card scan-card">
    <h2 class="card-title">{t.cleanup.stage[status.stage] ?? (status.stage || t.cleanup.scanning)}…</h2>
    <Progress
      big
      value={status.total > 0 ? status.done / status.total : null}
      label={t.cleanup.stage[status.stage] ?? t.cleanup.scanning}
      text={status.total > 0 ? t.cleanup.progress(status.done, status.total) : undefined}
    />
    <div class="line tabular">
      <span>
        {status.total > 0 ? t.cleanup.progress(status.done, status.total) : ''}
        {#if jobs.etaText('cleanup')}<span class="muted"> · {jobs.etaText('cleanup')}</span>{/if}
      </span>
      <button class="btn" disabled={stopping} onclick={stop}>
        <Icon path={mdiStop} size={18} />{stopping ? t.cleanup.stopping : t.cleanup.stop}
      </button>
    </div>
    {#if skipped > 0}
      <div class="notice warn"><Icon path={mdiHarddiskRemove} size={18} />{t.cleanup.skippedOffline(skipped)}</div>
    {/if}
  </section>
{:else}
  <div class="scan-row">
    {#if options}{@render options()}{/if}
    <button class="btn primary" disabled={starting || !!other || !status} onclick={start}>
      <Icon path={finishedAt ? mdiRefresh : mdiMagnify} size={20} />{finishedAt ? t.cleanup.rescan : t.cleanup.scan}
    </button>
    {#if finishedAt}
      <span class="muted small">{t.cleanup.lastScan(formatShortDateTime(finishedAt))}</span>
    {/if}
  </div>
  {#if other}
    <div class="notice"><Icon path={mdiAlertOutline} size={18} />{t.cleanup.otherRunning(t.cleanup.tool[other])}</div>
  {/if}
  {#if outcome?.stopped}
    <div class="notice warn" role="status">
      <Icon path={mdiStopCircleOutline} size={18} />
      <div><strong>{t.cleanup.runStopped}</strong><br />{t.cleanup.runStoppedHint}</div>
    </div>
  {/if}
  {#if outcome?.error}
    <div class="notice danger" role="alert">
      <Icon path={mdiAlertOutline} size={18} />
      <div class="selectable"><strong>{t.cleanup.runFailed}</strong><br />{outcome.error}</div>
    </div>
  {/if}
  {#if skipped > 0}
    <div class="notice warn"><Icon path={mdiHarddiskRemove} size={18} />{t.cleanup.skippedOffline(skipped)}</div>
  {/if}
{/if}

<style>
  .scan-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
  }
  .scan-card {
    max-width: 760px;
  }
  .line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .notice {
    margin-top: 12px;
    max-width: 760px;
    align-items: center;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
