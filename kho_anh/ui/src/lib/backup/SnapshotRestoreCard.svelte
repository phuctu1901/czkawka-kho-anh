<script lang="ts">
  import { mdiAlertOutline, mdiCheckCircleOutline, mdiDatabaseArrowDownOutline, mdiFolderOutline } from '@mdi/js';
  import { api, errorMessage } from '../api';
  import Icon from '../components/Icon.svelte';
  import { pickFolder } from '../folderPicker';
  import { t } from '../i18n';
  import type { RemoteSummary } from '../types';
  import { formatShortDateTime } from '../utils/date';

  /**
   * Downloads the database snapshot kept with the backup (albums, people, favourites) as a file into
   * a folder the user picks. It never replaces the database in use; taking the file into use is a
   * manual step, spelled out here.
   */
  /** `null` while what is on Drive is not known yet. */
  let { summary }: { summary: RemoteSummary | null } = $props();

  let target = $state<string | null>(null);
  let working = $state(false);
  let written = $state<string | null>(null);
  let error = $state<string | null>(null);

  /** Known to be missing; while the answer is still out the button stays usable and the backend decides. */
  const noSnapshot = $derived(!!summary && !summary.snapshotAt);

  async function choose() {
    const p = await pickFolder(t.backup.snapshot.dialog);
    if (p) {
      target = p;
      error = null;
    }
  }

  async function download() {
    if (!target) return;
    working = true;
    error = null;
    written = null;
    try {
      written = await api.restoreLibrarySnapshot(target);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      working = false;
    }
  }
</script>

<section class="card">
  <h2 class="card-title"><Icon path={mdiDatabaseArrowDownOutline} size={20} />{t.backup.snapshot.title}</h2>
  <p class="muted">{t.backup.snapshot.body}</p>
  {#if summary?.snapshotAt}
    <p class="muted small">{t.backup.snapshot.age(formatShortDateTime(summary.snapshotAt))}</p>
  {/if}

  {#if noSnapshot}
    <div class="notice"><Icon path={mdiAlertOutline} size={18} />{t.backup.snapshot.none}</div>
  {:else}
    <div class="dest">
      <Icon path={mdiFolderOutline} size={20} />
      <div class="min0 grow">
        <div class="muted small">{t.backup.snapshot.target}</div>
        {#if target}
          <div class="mono path selectable" title={target}>{target}</div>
        {:else}
          <div class="muted">{t.backup.restoreNoTarget}</div>
        {/if}
      </div>
      <button class="btn" disabled={working} onclick={choose}>{t.backup.restoreChoose}</button>
    </div>
    <div class="actions">
      <button class="btn" disabled={working || !target} onclick={download}>
        {#if working}
          <span class="spinner tiny"></span>{t.backup.snapshot.working}
        {:else}
          <Icon path={mdiDatabaseArrowDownOutline} size={20} />{t.backup.snapshot.download}
        {/if}
      </button>
      {#if !target}
        <span class="muted small">{t.backup.snapshot.needTarget}</span>
      {/if}
    </div>
  {/if}

  {#if error}
    <div class="notice danger" role="alert">
      <Icon path={mdiAlertOutline} size={18} />
      <div class="selectable"><strong>{t.backup.snapshot.error}</strong><br />{error}</div>
    </div>
  {/if}
  {#if written}
    <div class="notice ok" role="status">
      <Icon path={mdiCheckCircleOutline} size={18} />
      <div class="min0">
        <strong>{t.backup.snapshot.done}</strong>
        <div class="mono written selectable">{written}</div>
        {t.backup.snapshot.untouched}
      </div>
    </div>
  {/if}

  <details class="guide" open={!!written}>
    <summary>{t.backup.snapshot.howTitle}</summary>
    <ol>
      {#each t.backup.snapshot.howSteps as step, i (i)}<li>{step}</li>{/each}
    </ol>
    <p class="small">{t.backup.snapshot.howNote}</p>
  </details>
</section>

<style>
  p {
    margin: 0 0 12px;
  }
  .card-title {
    margin-bottom: 8px;
  }
  .min0 {
    min-width: 0;
  }
  .grow {
    flex: 1;
  }
  .dest {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 12px 12px 14px;
    border: 1px solid var(--border);
    border-radius: 12px;
    color: var(--fg-muted);
  }
  .path {
    color: var(--fg);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 16px;
  }
  .notice {
    margin-top: 12px;
  }
  .written {
    margin: 2px 0 4px;
    word-break: break-all;
  }
  .spinner.tiny {
    width: 18px;
    height: 18px;
    border-width: 2px;
    flex: none;
  }
  .guide {
    margin-top: 16px;
    padding: 10px 14px;
    border-radius: 10px;
    background: var(--bg-muted);
  }
  .guide summary {
    color: var(--primary);
  }
  .guide ol {
    margin: 10px 0 8px;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--fg-muted);
    -webkit-user-select: text;
    user-select: text;
  }
  .guide p {
    margin: 0 0 2px;
    color: var(--fg-muted);
  }
</style>
