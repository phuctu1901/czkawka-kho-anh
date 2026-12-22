<script lang="ts">
  // The running state of an organize (or undo) job: what it is doing, how far, and how to stop it.
  import { mdiHarddisk, mdiStop } from '@mdi/js';
  import Icon from '../../components/Icon.svelte';
  import Progress from '../../components/Progress.svelte';
  import { t } from '../../i18n';
  import { jobs } from '../../stores/jobs.svelte';
  import type { CleanupStatus } from '../../types';

  let { status, stopping, onstop }: { status: CleanupStatus; stopping: boolean; onstop: () => void } = $props();

  const stage = $derived(t.cleanup.stage[status.stage] ?? (status.stage || t.cleanup.organize.running));
  const eta = $derived(jobs.etaText('cleanup'));
</script>

<section class="card">
  <h2 class="card-title">{stage}…</h2>
  <Progress
    big
    value={status.total > 0 ? status.done / status.total : null}
    label={stage}
    text={status.total > 0 ? t.cleanup.progress(status.done, status.total) : undefined}
  />
  <div class="line tabular">
    {status.total > 0 ? t.cleanup.progress(status.done, status.total) : ''}
    {#if eta}<span class="muted"> · {eta}</span>{/if}
  </div>
  <div class="notice warn"><Icon path={mdiHarddisk} size={18} />{t.cleanup.organize.keepDrive}</div>
  <div class="actions">
    <button class="btn" disabled={stopping} onclick={onstop}>
      <Icon path={mdiStop} size={18} />{stopping ? t.cleanup.stopping : t.cleanup.stop}
    </button>
    <span class="muted small">{t.cleanup.organize.stopHint}</span>
  </div>
</section>

<style>
  .line {
    font-weight: 600;
    margin-bottom: 12px;
  }
  .line .muted {
    font-weight: 400;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 16px;
  }
</style>
