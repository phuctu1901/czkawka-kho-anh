<script lang="ts">
  import { mdiAlertOutline, mdiCloudCheckOutline, mdiCloudOffOutline, mdiRefresh } from '@mdi/js';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import type { RemoteSummary } from '../types';
  import { formatShortDateTime } from '../utils/date';
  import { formatBytes } from '../utils/format';

  /**
   * What the backup on Google Drive holds right now. The owner of the state is the page (the
   * snapshot card needs the same answer); this block only shows it and asks for a fresh one.
   */
  let {
    summary,
    loading,
    error,
    onrefresh,
  }: {
    summary: RemoteSummary | null;
    loading: boolean;
    error: string | null;
    onrefresh: () => void;
  } = $props();

  const empty = $derived(!!summary && summary.manifestGeneration === 0);
</script>

<div class="remote" aria-busy={loading}>
  <div class="head">
    <span class="title">{t.backup.remote.title}</span>
    <button class="btn ghost" disabled={loading} onclick={onrefresh}>
      <Icon path={mdiRefresh} size={18} />{loading ? t.backup.remote.checking : t.backup.remote.refresh}
    </button>
  </div>
  {#if error}
    <div class="notice danger">
      <Icon path={mdiAlertOutline} size={18} />
      <div class="selectable"><strong>{t.backup.remote.error}</strong><br />{error}</div>
    </div>
  {:else if !summary}
    <div class="line muted" role="status"><div class="spinner tiny"></div>{t.backup.remote.asking}</div>
  {:else if empty}
    <div class="line muted"><Icon path={mdiCloudOffOutline} size={20} />{t.backup.remote.none}</div>
  {:else}
    <div class="line">
      <span class="ok"><Icon path={mdiCloudCheckOutline} size={20} /></span>
      <span class="tabular">{t.backup.remote.files(summary.files, formatBytes(summary.bytes))}</span>
    </div>
    <div class="muted small sub">
      {summary.snapshotAt
        ? t.backup.remote.snapshot(formatShortDateTime(summary.snapshotAt))
        : t.backup.remote.noSnapshot}
    </div>
  {/if}
</div>

<style>
  .remote {
    margin-top: 4px;
    padding: 10px 12px 12px 14px;
    border: 1px solid var(--border);
    border-radius: 12px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .title {
    flex: 1;
    font-size: 13px;
    color: var(--fg-muted);
  }
  .head .btn {
    height: 32px;
    padding: 0 12px;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
    font-weight: 500;
  }
  .line.muted {
    font-weight: 400;
  }
  .ok {
    display: inline-flex;
    color: var(--ok);
  }
  .sub {
    margin: 2px 0 0 28px;
  }
  .notice {
    margin-top: 8px;
  }
  .spinner.tiny {
    width: 18px;
    height: 18px;
    border-width: 2px;
    flex: none;
  }
</style>
