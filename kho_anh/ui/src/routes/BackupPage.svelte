<script lang="ts">
  import {
    mdiAlertOutline,
    mdiBackupRestore,
    mdiCheckCircle,
    mdiCheckCircleOutline,
    mdiCloudUploadOutline,
    mdiContentCopy,
    mdiFolderOutline,
    mdiInformationOutline,
    mdiKeyVariant,
    mdiLogin,
    mdiLogout,
    mdiPlay,
    mdiRefresh,
    mdiStop,
  } from '@mdi/js';
  import { untrack } from 'svelte';
  import { api, errorMessage } from '../lib/api';
  import RemoteSummaryBlock from '../lib/backup/RemoteSummary.svelte';
  import SnapshotRestoreCard from '../lib/backup/SnapshotRestoreCard.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import Progress from '../lib/components/Progress.svelte';
  import Modal from '../lib/components/Modal.svelte';
  import { pickFolder } from '../lib/folderPicker';
  import { t } from '../lib/i18n';
  import { backup } from '../lib/stores/backup.svelte';
  import { confirmDialog } from '../lib/stores/dialogs.svelte';
  import { formatEta, jobs } from '../lib/stores/jobs.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import type { BackupConfig, BackupOptions, RemoteSummary } from '../lib/types';
  import { formatShortDateTime } from '../lib/utils/date';
  import { formatBytes } from '../lib/utils/format';

  const DEFAULT_LIMIT_KBPS = 2000;

  void backup.init();

  const config = $derived(backup.config);
  const status = $derived(backup.status);
  const restore = $derived(backup.restore);
  const running = $derived(status?.running ?? false);
  const restoring = $derived(restore?.running ?? false);

  /** 1 = OAuth client, 2 = sign in, 3 = key, 4 = everything is set up. */
  const step = $derived(!config ? 0 : !config.clientIdSet ? 1 : !config.account ? 2 : !config.hasKey ? 3 : 4);

  let busy = $state(false);

  // Step 1
  let editingClient = $state(false);
  let clientId = $state('');
  let clientSecret = $state('');
  // Step 2
  let signingIn = $state(false);
  // Step 3
  let importing = $state(false);
  let recoveryInput = $state('');
  /** The freshly created recovery code; held only while its dialog is open. */
  let recoveryCode = $state<string | null>(null);
  let acknowledged = $state(false);
  // Dashboard
  let limitDraft = $state(DEFAULT_LIMIT_KBPS);
  // Restore
  let restoreTarget = $state<string | null>(null);

  // What is on Drive (asks Google, a few seconds)
  let remote = $state<RemoteSummary | null>(null);
  let remoteLoading = $state(false);
  let remoteError = $state<string | null>(null);

  $effect(() => {
    if (config?.bandwidthLimitKbps != null) limitDraft = config.bandwidthLimitKbps;
  });

  async function loadRemote() {
    if (remoteLoading) return;
    remoteLoading = true;
    try {
      remote = await api.backupRemoteSummary();
      remoteError = null;
    } catch (e) {
      remoteError = errorMessage(e);
    } finally {
      remoteLoading = false;
    }
  }

  // Asked once the backup is fully set up and the page is open, and again after each backup run.
  let remoteSeenRunning = false;
  $effect(() => {
    if (step !== 4) return;
    const fresh = remoteSeenRunning && !running;
    remoteSeenRunning = running;
    if (fresh || untrack(() => !remote && !remoteError)) untrack(() => void loadRemote());
  });

  const uploadFraction = $derived.by(() => {
    if (!status) return 0;
    if (status.totalBytes > 0) return status.uploadedBytes / status.totalBytes;
    return status.total > 0 ? status.uploaded / status.total : 0;
  });
  /** Time left at the current upload speed; falls back to the shell's rate-based estimate. */
  const uploadEta = $derived.by(() => {
    if (!status?.running) return '';
    const left = status.totalBytes - status.uploadedBytes;
    if (status.stage === 'uploading' && status.speedBytesPerSec > 0 && left > 0) return formatEta(left / status.speedBytesPerSec);
    return jobs.etaText('backup');
  });
  const drivePct = $derived(
    status?.driveUsedBytes != null && status.driveLimitBytes
      ? Math.min(100, (status.driveUsedBytes / status.driveLimitBytes) * 100)
      : null,
  );
  /** Bytes still to upload vs. what is left on Drive; `null` when it fits or the quota is unknown. */
  const quotaShort = $derived.by(() => {
    if (!status || status.driveUsedBytes == null || !status.driveLimitBytes) return null;
    const need = Math.max(0, status.totalBytes - status.uploadedBytes);
    const free = Math.max(0, status.driveLimitBytes - status.driveUsedBytes);
    return need > free ? { need, free } : null;
  });
  const restoreFraction = $derived.by(() => {
    if (!restore) return null;
    if (restore.totalBytes > 0) return restore.doneBytes / restore.totalBytes;
    return restore.total > 0 ? restore.done / restore.total : null;
  });
  const restoreFinished = $derived(!!restore && !restore.running && (restore.total > 0 || restore.errors.length > 0));

  /** Runs a backend call, reports a failure as a toast and re-reads the state afterwards. */
  async function run(fn: () => Promise<unknown>, okMessage?: string): Promise<boolean> {
    busy = true;
    try {
      await fn();
      if (okMessage) toasts.show(okMessage);
      return true;
    } catch (e) {
      toasts.error(errorMessage(e));
      return false;
    } finally {
      await backup.refresh();
      busy = false;
    }
  }

  async function saveClient(e: SubmitEvent) {
    e.preventDefault();
    const id = clientId.trim();
    const secret = clientSecret.trim();
    if (!id || !secret) return;
    if (await run(() => api.backupSetClient(id, secret), t.backup.clientSaved)) {
      clientId = '';
      clientSecret = '';
      editingClient = false;
    }
  }

  async function signIn() {
    signingIn = true;
    await run(() => api.backupSignIn());
    signingIn = false;
  }

  async function createKey() {
    busy = true;
    try {
      acknowledged = false;
      recoveryCode = await api.backupCreateKey();
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busy = false;
    }
  }

  async function closeRecovery() {
    if (!acknowledged) return;
    recoveryCode = null;
    await backup.refresh();
  }

  async function copyRecovery() {
    if (!recoveryCode) return;
    try {
      await navigator.clipboard.writeText(recoveryCode);
      toasts.show(t.backup.recoveryCopied);
    } catch {
      toasts.error(t.backup.copyFailed);
    }
  }

  async function importKey(e: SubmitEvent) {
    e.preventDefault();
    const code = recoveryInput.trim();
    if (!code) return;
    if (await run(() => api.backupImportKey(code), t.backup.keyImported)) {
      recoveryInput = '';
      importing = false;
    }
  }

  function setOptions(patch: Partial<BackupOptions>) {
    if (!config) return;
    const next: BackupOptions = {
      enabled: config.enabled,
      autoBackup: config.autoBackup,
      bandwidthLimitKbps: config.bandwidthLimitKbps,
      ...patch,
    };
    return run(() => api.backupSetOptions(next));
  }

  function applyLimit() {
    const v = Math.round(Number(limitDraft));
    if (!Number.isFinite(v) || v <= 0) {
      limitDraft = config?.bandwidthLimitKbps ?? DEFAULT_LIMIT_KBPS;
      return;
    }
    if (v !== config?.bandwidthLimitKbps) void setOptions({ bandwidthLimitKbps: v });
  }

  async function start() {
    // Starting by hand is the user turning backup on.
    if (config && !config.enabled && !(await setOptions({ enabled: true }))) return;
    await run(() => api.backupStart());
  }

  async function chooseRestoreTarget() {
    const p = await pickFolder(t.backup.restoreDialog);
    if (p) restoreTarget = p;
  }

  async function startRestore() {
    const target = restoreTarget;
    if (!target) return;
    const ok = await confirmDialog({
      title: t.backup.restoreConfirmTitle,
      body: t.backup.restoreConfirmBody(target),
      confirmLabel: t.backup.restoreAll,
    });
    if (ok) await run(() => api.restoreStart(target, null));
  }
</script>

{#snippet stepHead(n: number, title: string)}
  <h2 class="card-title">
    {#if step > n}
      <span class="ok"><Icon path={mdiCheckCircle} size={24} /></span>
    {:else}
      <span class="num">{n}</span>
    {/if}
    {title}
  </h2>
{/snippet}

{#snippet setupSteps(config: BackupConfig)}
      <!-- Step 1: the user's own Google OAuth client -->
      <section class="card">
        {@render stepHead(1, t.backup.clientTitle)}
        {#if config.clientIdSet && !editingClient}
          <div class="done-row">
            <span class="muted grow">{t.backup.clientSet}</span>
            <button class="btn ghost" disabled={running || restoring} onclick={() => (editingClient = true)}>
              {t.backup.change}
            </button>
          </div>
        {:else}
          <p class="muted">{t.backup.clientBody}</p>
          <details class="guide">
            <summary>{t.backup.guideSummary}</summary>
            <ol>
              {#each t.backup.guideSteps as s, i (i)}<li>{s}</li>{/each}
            </ol>
          </details>
          <form class="fields" onsubmit={saveClient}>
            <label>
              <span>{t.backup.clientId}</span>
              <input class="input mono" autocomplete="off" spellcheck="false" bind:value={clientId} />
            </label>
            <label>
              <span>{t.backup.clientSecret}</span>
              <input
                class="input mono"
                type="password"
                autocomplete="off"
                spellcheck="false"
                bind:value={clientSecret}
              />
            </label>
            <div class="muted small">{t.backup.clientSecretHint}</div>
            <div class="actions">
              <button class="btn primary" type="submit" disabled={busy || !clientId.trim() || !clientSecret.trim()}>
                {t.backup.clientSave}
              </button>
              {#if config.clientIdSet}
                <button
                  class="btn ghost"
                  type="button"
                  onclick={() => {
                    editingClient = false;
                    clientId = '';
                    clientSecret = '';
                  }}
                >
                  {t.common.cancel}
                </button>
              {/if}
            </div>
          </form>
        {/if}
      </section>

      <!-- Step 2: Google sign-in -->
      <section class="card" class:locked={step < 2}>
        {@render stepHead(2, t.backup.signInTitle)}
        {#if config.account}
          <div class="done-row">
            <span class="grow selectable">{t.backup.signedInAs(config.account)}</span>
            <button
              class="btn ghost"
              disabled={busy || running || restoring}
              onclick={() => run(() => api.backupSignOut(), t.backup.signedOut)}
            >
              <Icon path={mdiLogout} size={18} />{t.backup.signOut}
            </button>
          </div>
          {#if status?.driveUsedBytes != null}
            <div class="muted small drive">
              {status.driveLimitBytes
                ? t.backup.driveUsage(formatBytes(status.driveUsedBytes), formatBytes(status.driveLimitBytes))
                : t.backup.driveUnlimited(formatBytes(status.driveUsedBytes))}
            </div>
            {#if drivePct != null}
              <div class="progress" class:full={drivePct > 90}><div style="width: {drivePct}%"></div></div>
            {/if}
          {/if}
        {:else}
          <p class="muted">{t.backup.signInBody}</p>
          {#if step === 2}
            {#if signingIn}
              <div class="notice"><div class="spinner tiny"></div>{t.backup.signingIn}</div>
            {:else}
              <div class="actions">
                <button class="btn primary" disabled={busy} onclick={signIn}>
                  <Icon path={mdiLogin} size={20} />{t.backup.signIn}
                </button>
              </div>
            {/if}
          {/if}
        {/if}
      </section>

      <!-- Step 3: encryption key -->
      <section class="card" class:locked={step < 3}>
        {@render stepHead(3, t.backup.keyTitle)}
        {#if config.hasKey}
          <div class="done-row"><span class="muted grow">{t.backup.keySet}</span></div>
        {:else}
          <p class="muted">{t.backup.keyBody}</p>
          {#if step === 3}
            {#if importing}
              <form class="fields" onsubmit={importKey}>
                <div class="muted small">{t.backup.importHint}</div>
                <textarea
                  class="input mono code-input"
                  rows="3"
                  autocomplete="off"
                  spellcheck="false"
                  placeholder={t.backup.importPlaceholder}
                  aria-label={t.backup.importPlaceholder}
                  bind:value={recoveryInput}
                ></textarea>
                <div class="actions">
                  <button class="btn primary" type="submit" disabled={busy || !recoveryInput.trim()}>
                    {t.backup.importKey}
                  </button>
                  <button
                    class="btn ghost"
                    type="button"
                    onclick={() => {
                      importing = false;
                      recoveryInput = '';
                    }}
                  >
                    {t.common.cancel}
                  </button>
                </div>
              </form>
            {:else}
              <div class="actions">
                <button class="btn primary" disabled={busy} onclick={createKey}>
                  <Icon path={mdiKeyVariant} size={20} />{t.backup.createKey}
                </button>
                <button class="btn ghost" disabled={busy} onclick={() => (importing = true)}>{t.backup.haveCode}</button>
              </div>
            {/if}
          {/if}
        {/if}
      </section>
{/snippet}

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.backup.title}</h1>
  </div>

  <div class="card-stack">
    <p class="muted intro">{t.backup.intro}</p>

    {#if backup.loadError}
      <section class="card">
        <h2 class="card-title">{t.backup.loadError}</h2>
        <p class="muted selectable">{backup.loadError}</p>
        <button class="btn" onclick={() => backup.refresh()}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
      </section>
    {:else if !config}
      <section class="card center"><div class="spinner" role="status" aria-label={t.common.loading}></div></section>
    {:else}
      {#if step === 4 && status}
        <section class="card">
          <h2 class="card-title"><Icon path={mdiCloudUploadOutline} size={20} />{t.backup.dashboard}</h2>

          <div class="line">
            <span>
              {#if running}
                {t.backup.stage[status.stage]}…
              {:else if status.total > 0 && status.uploaded >= status.total}
                {t.backup.allDone}
              {:else}
                {t.backup.summary(status.uploaded, status.total)}
              {/if}
            </span>
            {#if running}
              <span class="muted tabular">
                {#if status.speedBytesPerSec > 0}{t.backup.perSecond(formatBytes(status.speedBytesPerSec))}{/if}
                {#if uploadEta}· {uploadEta}{/if}
              </span>
            {/if}
          </div>
          <Progress
            big
            value={running && status.total === 0 ? null : uploadFraction}
            label={running ? t.backup.stage[status.stage] : t.backup.dashboard}
            text={t.backup.summary(status.uploaded, status.total)}
          />
          {#if running && status.currentFile}
            <div class="muted small current" title={status.currentFile}>
              {t.backup.currentFile}: <span class="mono">{status.currentFile}</span>
            </div>
          {/if}

          <div class="stats">
            <div><b>{status.uploaded.toLocaleString(t.locale)}</b><span>{t.backup.uploaded}</span></div>
            <div><b>{status.pending.toLocaleString(t.locale)}</b><span>{t.backup.pending}</span></div>
            <div class:bad={status.failed > 0}>
              <b>{status.failed.toLocaleString(t.locale)}</b><span>{t.backup.failed}</span>
            </div>
            <div>
              <b>{t.backup.bytesOf(formatBytes(status.uploadedBytes), formatBytes(status.totalBytes))}</b>
              <span>{t.backup.bytes}</span>
            </div>
          </div>

          <div class="muted small">
            {status.lastBackupAt
              ? t.backup.lastBackup(formatShortDateTime(status.lastBackupAt))
              : t.backup.neverBackedUp} · {t.backup.folder(config.folderName)}
          </div>

          {#if status.lastError}
            <div class="notice danger">
              <Icon path={mdiAlertOutline} size={18} />
              <div class="selectable"><strong>{t.backup.lastError}:</strong> {status.lastError}</div>
            </div>
          {/if}
          {#if quotaShort}
            <div class="notice warn">
              <Icon path={mdiAlertOutline} size={18} />
              {t.backup.quotaWarning(formatBytes(quotaShort.need), formatBytes(quotaShort.free))}
            </div>
          {/if}

          <div class="actions">
            {#if running}
              <button class="btn" disabled={busy} onclick={() => run(() => api.backupStop())}>
                <Icon path={mdiStop} size={20} />{t.backup.stop}
              </button>
              <span class="muted small">{t.backup.stopHint}</span>
            {:else}
              <button class="btn primary" disabled={busy || restoring} onclick={start}>
                <Icon path={mdiPlay} size={20} />{t.backup.start}
              </button>
              {#if restoring}<span class="muted small">{t.backup.waitRestore}</span>{/if}
            {/if}
          </div>

          <div class="options option-list">
            <label class="option">
              <div class="grow">
                <div class="opt-title">{t.backup.autoBackup}</div>
                <div class="muted small">{t.backup.autoBackupHint}</div>
              </div>
              <input
                class="switch"
                type="checkbox"
                role="switch"
                checked={config.autoBackup}
                disabled={busy}
                onchange={(e) => setOptions({ autoBackup: e.currentTarget.checked, enabled: config.enabled || e.currentTarget.checked })}
              />
            </label>
            <div class="option plain">
              <div class="grow">
                <div class="opt-title">{t.backup.limit}</div>
                <div class="muted small">{t.backup.limitHint}</div>
              </div>
              {#if config.bandwidthLimitKbps != null}
                <span class="limit">
                  <input
                    class="input"
                    type="number"
                    min="1"
                    step="100"
                    aria-label={t.backup.limit}
                    bind:value={limitDraft}
                    onchange={applyLimit}
                  />
                  {t.backup.limitUnit}
                </span>
              {/if}
              <input
                class="switch"
                type="checkbox"
                role="switch"
                aria-label={t.backup.limit}
                checked={config.bandwidthLimitKbps != null}
                disabled={busy}
                onchange={(e) => setOptions({ bandwidthLimitKbps: e.currentTarget.checked ? DEFAULT_LIMIT_KBPS : null })}
              />
            </div>
          </div>

          <p class="foot"><Icon path={mdiInformationOutline} size={18} />{t.backup.appendOnly}</p>
        </section>

        <section class="card">
          <h2 class="card-title"><Icon path={mdiBackupRestore} size={20} />{t.backup.restore}</h2>
          <p class="muted">{t.backup.restoreBody}</p>
          <RemoteSummaryBlock summary={remote} loading={remoteLoading} error={remoteError} onrefresh={loadRemote} />

          {#if restoring && restore}
            <div class="line">
              <span>{t.backup.restoreRunning}…</span>
              <span class="muted">
                {t.backup.restoreProgress(restore.done, restore.total)}
                {#if restore.totalBytes > 0}
                  · {formatBytes(restore.doneBytes)} / {formatBytes(restore.totalBytes)}{/if}
              </span>
            </div>
            <Progress
              big
              value={restoreFraction}
              label={t.backup.restoreRunning}
              text={t.backup.restoreProgress(restore.done, restore.total)}
            />
            {#if jobs.etaText('restore')}<div class="muted small">{jobs.etaText('restore')}</div>{/if}
            {#if restore.errors.length}
              <div class="notice warn">
                <Icon path={mdiAlertOutline} size={18} />{t.backup.restoreErrors(restore.errors.length)}
              </div>
            {/if}
            <div class="actions">
              <button class="btn" disabled={busy} onclick={() => run(() => api.restoreStop())}>
                <Icon path={mdiStop} size={20} />{t.backup.restoreStop}
              </button>
            </div>
          {:else}
            {#if restoreFinished && restore}
              {@const stopped = restore.done < restore.total}
              <div class="notice {stopped || restore.errors.length ? 'warn' : 'ok'}">
                <Icon path={stopped || restore.errors.length ? mdiAlertOutline : mdiCheckCircleOutline} size={18} />
                <div>
                  <strong>{stopped ? t.backup.restoreStopped : t.backup.restoreDone}</strong> ·
                  {t.backup.restoreProgress(restore.done, restore.total)} · {formatBytes(restore.doneBytes)}
                </div>
              </div>
              {#if restore.errors.length}
                <details class="errors">
                  <summary>{t.backup.restoreErrors(restore.errors.length)}</summary>
                  <ul class="error-list">
                    {#each restore.errors as err, i (i)}<li>{err}</li>{/each}
                  </ul>
                </details>
              {/if}
            {/if}
            <div class="dest">
              <Icon path={mdiFolderOutline} size={20} />
              <div class="min0 grow">
                <div class="muted small">{t.backup.restoreTarget}</div>
                {#if restoreTarget}
                  <div class="mono path selectable" title={restoreTarget}>{restoreTarget}</div>
                {:else}
                  <div class="muted">{t.backup.restoreNoTarget}</div>
                {/if}
              </div>
              <button class="btn" onclick={chooseRestoreTarget}>{t.backup.restoreChoose}</button>
            </div>
            <div class="actions">
              <button class="btn primary" disabled={busy || running || !restoreTarget} onclick={startRestore}>
                <Icon path={mdiBackupRestore} size={20} />{t.backup.restoreAll}
              </button>
              {#if running}
                <span class="muted small">{t.backup.waitBackup}</span>
              {:else if !restoreTarget}
                <span class="muted small">{t.backup.restoreNeedTarget}</span>
              {/if}
            </div>
          {/if}
        </section>

        <SnapshotRestoreCard summary={remote} />

        <details class="setup">
          <summary>{t.backup.setupDone}</summary>
          <div class="card-stack">{@render setupSteps(config)}</div>
        </details>
      {:else}
        {@render setupSteps(config)}
      {/if}
    {/if}
  </div>
</div>

{#if recoveryCode}
  <Modal title={t.backup.recoveryTitle} width={520} dismissable={false} onclose={closeRecovery}>
    <p class="modal-text">{t.backup.recoveryOnce}</p>
    <div class="code-box">
      <code class="selectable">{recoveryCode}</code>
      <button class="btn" onclick={copyRecovery}><Icon path={mdiContentCopy} size={18} />{t.backup.recoveryCopy}</button>
    </div>
    <div class="notice danger"><Icon path={mdiAlertOutline} size={18} />{t.backup.recoveryWarning}</div>
    <label class="ack">
      <input type="checkbox" bind:checked={acknowledged} />
      {t.backup.recoveryAck}
    </label>
    {#snippet actions()}
      <button class="btn primary" disabled={!acknowledged} onclick={closeRecovery}>{t.backup.done}</button>
    {/snippet}
  </Modal>
{/if}

<style>
  p {
    margin: 0 0 12px;
  }
  .intro {
    margin: 0;
  }
  .center {
    display: grid;
    place-items: center;
    min-height: 160px;
  }
  .min0 {
    min-width: 0;
  }
  .grow {
    flex: 1;
  }
  .ok {
    color: var(--ok);
    display: inline-flex;
  }
  .card.locked {
    opacity: 0.55;
  }
  .card-title {
    margin-bottom: 8px;
  }
  .num {
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--primary);
    color: var(--primary-fg);
    font-size: 13px;
    font-weight: 700;
  }
  .done-row {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 38px;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 16px;
  }
  .notice {
    margin-top: 12px;
    align-items: center;
  }
  .spinner.tiny {
    width: 18px;
    height: 18px;
    border-width: 2px;
    flex: none;
  }

  .guide {
    margin-bottom: 16px;
    padding: 10px 14px;
    border-radius: 10px;
    background: var(--bg-muted);
  }
  .guide summary {
    color: var(--primary);
  }
  .guide ol {
    margin: 10px 0 2px;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--fg-muted);
    -webkit-user-select: text;
    user-select: text;
  }
  .fields {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    font-weight: 600;
  }
  .fields .actions {
    margin-top: 6px;
  }
  .code-input {
    height: auto;
    padding: 10px 14px;
    resize: vertical;
  }

  .drive {
    margin: 8px 0 6px;
  }
  .progress.full > div {
    background: var(--danger);
  }
  .setup > summary {
    cursor: pointer;
    padding: 8px 4px;
    color: var(--fg-muted);
    font-weight: 500;
    border-radius: 8px;
  }
  .setup[open] > summary {
    margin-bottom: 8px;
  }
  .line {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-weight: 600;
    margin-top: 8px;
  }
  .line .muted {
    font-weight: 400;
  }
  .current {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, 1fr) 1.6fr;
    gap: 8px;
    margin: 14px 0;
  }
  .stats > div {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 12px 14px;
    border-radius: 12px;
    background: var(--bg-muted);
  }
  .stats b {
    font-size: 18px;
    font-weight: 600;
    white-space: nowrap;
  }
  .stats span {
    font-size: 12px;
    color: var(--fg-muted);
  }
  .stats .bad b {
    color: var(--danger);
  }

  .options {
    margin-top: 20px;
  }
  .limit {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    color: var(--fg-muted);
  }
  .limit .input {
    width: 96px;
    height: 34px;
    text-align: right;
  }
  .foot {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 16px 0 0;
    font-size: 13px;
    color: var(--fg-muted);
  }

  .dest {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 12px;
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
  .errors {
    margin-top: 10px;
  }

  .modal-text {
    color: var(--fg-muted);
  }
  .code-box {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 12px 12px 16px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--bg-muted);
  }
  .code-box code {
    flex: 1;
    min-width: 0;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 14px;
    line-height: 1.6;
    word-break: break-all;
  }
  .ack {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-top: 16px;
    font-weight: 500;
    cursor: pointer;
  }
  .ack input {
    width: 18px;
    height: 18px;
    accent-color: var(--primary);
  }
</style>
