<script lang="ts">
  import {
    mdiAlertOutline,
    mdiClose,
    mdiCreationOutline,
    mdiEyeOffOutline,
    mdiEyeOutline,
    mdiFolderOutline,
    mdiFolderPlusOutline,
    mdiHarddiskRemove,
    mdiRefresh,
  } from '@mdi/js';
  import { api, errorMessage } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import Progress from '../lib/components/Progress.svelte';
  import { pickFolder } from '../lib/folderPicker';
  import { t } from '../lib/i18n';
  import { confirmDialog } from '../lib/stores/dialogs.svelte';
  import { jobs } from '../lib/stores/jobs.svelte';
  import { library } from '../lib/stores/library.svelte';
  import { theme, type ThemePref } from '../lib/stores/theme.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import { formatShortDateTime } from '../lib/utils/date';
  import { formatBytes } from '../lib/utils/format';

  let draft = $state<string[]>([...library.roots]);
  let pasted = $state('');
  let saving = $state(false);
  /** Why the folder list was refused (two folders inside each other, a relative path). */
  let rootsError = $state<string | null>(null);
  /** Days between full comparisons; `null` until read. */
  let fullScanDays = $state<number | null>(null);
  let fullScanSaved = 7;
  let fullScanError = $state<string | null>(null);

  api
    .scanSettings()
    .then((s) => {
      fullScanDays = fullScanSaved = s.fullScanIntervalDays;
    })
    .catch((e) => (fullScanError = errorMessage(e)));

  const dirty = $derived(
    draft.length !== library.roots.length || draft.some((r, i) => r !== library.roots[i]),
  );
  const status = $derived(library.status);
  const ml = $derived(library.ml);
  const offline = $derived(new Set(status?.offlineRoots ?? []));
  const watched = $derived(new Set(status?.watching ?? []));
  const removed = $derived(library.roots.filter((r) => !draft.includes(r)));

  function addRoot(path: string) {
    const p = path.trim();
    rootsError = null;
    if (p && !draft.includes(p)) draft = [...draft, p];
  }

  async function browse() {
    const p = await pickFolder();
    if (p) addRoot(p);
  }

  async function save() {
    // Dropping a folder hides its photos from the app; make that a deliberate step.
    if (removed.length) {
      const ok = await confirmDialog({
        title: t.settings.removeTitle(removed.length),
        body: `${t.settings.removeBody}\n\n${removed.join('\n')}`,
        confirmLabel: t.settings.removeConfirm,
        danger: true,
      });
      if (!ok) return;
    }
    saving = true;
    rootsError = null;
    try {
      await library.setRoots(draft);
      toasts.show(t.toast.rootsSaved);
    } catch (e) {
      // Stays next to the list until the list changes: the message names the folders to fix.
      rootsError = errorMessage(e);
    } finally {
      saving = false;
    }
  }

  async function saveFullScan() {
    const days = Math.round(Number(fullScanDays));
    if (!Number.isFinite(days) || days < 1 || days > 90) {
      fullScanDays = fullScanSaved;
      return;
    }
    fullScanDays = days;
    if (days === fullScanSaved) return;
    try {
      await api.setScanSettings({ fullScanIntervalDays: days });
      fullScanSaved = days;
      toasts.show(t.settings.fullScanSaved);
    } catch (e) {
      fullScanDays = fullScanSaved;
      toasts.error(errorMessage(e));
    }
  }

  const themes: { value: ThemePref; label: string }[] = [
    { value: 'system', label: t.theme.system },
    { value: 'light', label: t.theme.light },
    { value: 'dark', label: t.theme.dark },
  ];
</script>

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.settings.title}</h1>
  </div>

  <div class="sections">
    <section class="card">
      <h2>{t.settings.library}</h2>
      <p class="muted">{t.settings.libraryHint}</p>

      <ul class="roots">
        {#each draft as root (root)}
          <li>
            <Icon path={mdiFolderOutline} size={20} />
            <span class="path selectable" title={root}>{root}</span>
            {#if offline.has(root)}
              <span class="pill warn" title={t.shell.offlineLong}>
                <Icon path={mdiHarddiskRemove} size={14} />{t.settings.rootOffline}
              </span>
            {:else if !library.roots.includes(root)}
              <span class="pill">{t.settings.rootNew}</span>
            {:else if watched.has(root)}
              <span class="pill ok" title={t.settings.rootWatchedHint}>
                <Icon path={mdiEyeOutline} size={14} />{t.settings.rootWatched}
              </span>
            {:else if status}
              <span class="pill" title={t.settings.rootNotWatchedHint}>
                <Icon path={mdiEyeOffOutline} size={14} />{t.settings.rootNotWatched}
              </span>
            {/if}
            <button
              class="icon-btn"
              title={t.settings.remove}
              aria-label={`${t.settings.remove}: ${root}`}
              onclick={() => {
                rootsError = null;
                draft = draft.filter((r) => r !== root);
              }}
            >
              <Icon path={mdiClose} size={18} />
            </button>
          </li>
        {:else}
          <li class="muted">{t.settings.noRoots}</li>
        {/each}
      </ul>

      <div class="row">
        <button class="btn" onclick={browse}><Icon path={mdiFolderPlusOutline} size={20} />{t.settings.addFolder}</button>
      </div>
      <form
        class="row"
        onsubmit={(e) => {
          e.preventDefault();
          addRoot(pasted);
          pasted = '';
        }}
      >
        <input class="input grow" placeholder={t.settings.pathPlaceholder} aria-label={t.settings.pastePath} bind:value={pasted} />
        <button class="btn" type="submit" disabled={!pasted.trim()}>{t.settings.add}</button>
      </form>

      {#if rootsError}
        <div class="notice danger" role="alert">
          <Icon path={mdiAlertOutline} size={18} />
          <div class="selectable"><strong>{t.settings.rootsError}</strong><br />{rootsError}</div>
        </div>
      {/if}

      <div class="row actions">
        {#if dirty}
          <button class="btn primary" disabled={saving} onclick={save}>{t.settings.saveAndScan}</button>
          <button
            class="btn ghost"
            disabled={saving}
            onclick={() => {
              rootsError = null;
              draft = [...library.roots];
            }}
          >
            {t.settings.discard}
          </button>
        {/if}
        <button
          class="btn"
          disabled={!library.roots.length || status?.running || dirty}
          title={dirty ? t.settings.scanAfterSave : undefined}
          onclick={() => library.scan()}
        >
          <Icon path={mdiRefresh} size={20} />
          {status?.running ? t.settings.scanning : t.settings.scan}
        </button>
      </div>

      {#if status}
        <div class="status">
          {#if status.running}
            <div class="status-line">
              <span>{t.settings.stage[status.stage]}</span>
              <span class="muted tabular">
                {#if status.total > 0}{t.jobs.files(status.done, status.total)}{/if}
                {#if jobs.etaText('index')}· {jobs.etaText('index')}{/if}
              </span>
            </div>
            <Progress
              value={status.total > 0 ? status.done / status.total : null}
              label={t.settings.stage[status.stage]}
              text={status.total > 0 ? t.jobs.files(status.done, status.total) : undefined}
            />
            <div class="muted small">
              {status.catchUp === 'none' ? t.settings.scanBackground : t.settings.catchUp[status.catchUp]}
            </div>
          {/if}
          <div class="muted small">
            {t.settings.assets(status.assetCount)} ·
            {status.lastIndexedAt
              ? t.settings.lastIndexed(formatShortDateTime(status.lastIndexedAt))
              : t.settings.neverIndexed}
          </div>
          {#if status.pendingChanges > 0 || status.lastChangeAt}
            <div class="muted small">
              {[
                status.pendingChanges > 0 ? t.jobs.pending(status.pendingChanges) : '',
                status.lastChangeAt ? t.settings.lastChange(formatShortDateTime(status.lastChangeAt)) : '',
              ]
                .filter(Boolean)
                .join(' · ')}
            </div>
          {/if}
        </div>
      {/if}

      <div class="option-list scan-options">
        <div class="option plain">
          <div class="grow">
            <div class="opt-title">{t.settings.fullScan}</div>
            <div class="muted small">{fullScanError ? `${t.settings.fullScanError}: ${fullScanError}` : t.settings.fullScanHint}</div>
          </div>
          {#if fullScanDays != null}
            <span class="days">
              <input
                class="input"
                type="number"
                min="1"
                max="90"
                step="1"
                aria-label={t.settings.fullScan}
                bind:value={fullScanDays}
                onchange={saveFullScan}
              />
              {t.settings.fullScanUnit}
            </span>
          {/if}
        </div>
      </div>
    </section>

    <section class="card">
      <h2><Icon path={mdiCreationOutline} size={20} />{t.settings.ai}</h2>
      <p class="muted">{t.settings.aiHint}</p>
      {#if ml}
        <div class="status">
          <div class="status-line">
            <span>{ml.modelsReady ? t.settings.aiReady : t.settings.aiNotReady}</span>
          </div>
          {#if ml.downloading}
            <div class="muted small">
              {t.settings.aiDownloading(formatBytes(ml.downloadedBytes), formatBytes(ml.totalBytes))}
            </div>
            <Progress
              value={ml.totalBytes ? ml.downloadedBytes / ml.totalBytes : null}
              label={t.jobs.aiDownloading}
              text={`${formatBytes(ml.downloadedBytes)} / ${formatBytes(ml.totalBytes)}`}
            />
          {/if}
          {#if ml.preparing}
            <div class="muted small">{t.settings.aiPreparing}</div>
            <Progress value={null} label={t.jobs.aiPreparing} />
          {/if}
          {#if ml.modelsReady && ml.total > 0}
            <div class="muted small tabular">{t.settings.aiClip(ml.clipDone, ml.total)}</div>
            <Progress value={ml.clipDone / ml.total} label={t.settings.aiClip(ml.clipDone, ml.total)} />
            <div class="muted small tabular">{t.settings.aiFaces(ml.facesDone, ml.total)}</div>
            <Progress value={ml.facesDone / ml.total} label={t.settings.aiFaces(ml.facesDone, ml.total)} />
            {#if ml.running}
              <div class="muted small">
                {jobs.etaText('ai') ? `${jobs.etaText('ai')}. ` : ''}{t.settings.aiBackground}
              </div>
            {/if}
          {/if}
        </div>
        <div class="row actions">
          <button
            class="btn primary"
            disabled={ml.downloading || ml.running}
            onclick={() => library.startMl()}
          >
            {#if ml.running || ml.downloading}
              {t.settings.aiRunning}
            {:else}
              {ml.modelsReady ? t.settings.aiRun : t.settings.aiStart}
            {/if}
          </button>
        </div>
      {:else}
        <div class="spinner" role="status" aria-label={t.common.loading}></div>
      {/if}
    </section>

    <section class="card">
      <h2>{t.settings.appearance}</h2>
      <div class="themes" role="radiogroup" aria-label={t.theme.label}>
        {#each themes as opt (opt.value)}
          <label class="theme-opt" class:on={theme.pref === opt.value}>
            <input
              type="radio"
              name="theme"
              value={opt.value}
              checked={theme.pref === opt.value}
              onchange={() => theme.set(opt.value)}
            />
            {opt.label}
          </label>
        {/each}
      </div>
    </section>
  </div>
</div>

<style>
  .sections {
    display: flex;
    flex-direction: column;
    gap: 16px;
    max-width: 760px;
  }
  h2 {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0 0 4px;
    font-size: 16px;
    font-weight: 600;
  }
  p {
    margin: 0 0 16px;
  }
  .roots {
    list-style: none;
    padding: 0;
    margin: 0 0 12px;
    border: 1px solid var(--border);
    border-radius: 12px;
  }
  .roots li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px 6px 6px 14px;
    min-height: 48px;
  }
  .roots li + li {
    border-top: 1px solid var(--border);
  }
  .path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 13px;
  }
  .row {
    display: flex;
    gap: 8px;
    margin-bottom: 10px;
  }
  .row.actions {
    margin-top: 16px;
  }
  .grow {
    flex: 1;
  }
  .status {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 12px;
  }
  .notice {
    margin-top: 12px;
  }
  .scan-options {
    margin-top: 16px;
  }
  .days {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--fg-muted);
  }
  .days .input {
    width: 72px;
    height: 34px;
    text-align: right;
  }
  .status-line {
    display: flex;
    justify-content: space-between;
    font-weight: 600;
  }
  .small {
    font-size: 13px;
  }
  .themes {
    display: flex;
    gap: 8px;
    margin-top: 12px;
  }
  .theme-opt {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 16px;
    border-radius: 12px;
    border: 1px solid var(--border);
    cursor: pointer;
  }
  .theme-opt:focus-within {
    outline: 2px solid var(--primary);
    outline-offset: 2px;
  }
  .theme-opt.on {
    border-color: var(--primary);
    background: var(--primary-soft);
    color: var(--primary);
    font-weight: 600;
  }
  .theme-opt input {
    accent-color: var(--primary);
  }
</style>
