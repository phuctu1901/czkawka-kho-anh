<script lang="ts">
  import {
    mdiAlertOutline,
    mdiCellphone,
    mdiCellphoneLock,
    mdiCheckCircleOutline,
    mdiDeleteOutline,
    mdiFolderOutline,
    mdiImageMultipleOutline,
    mdiLaptop,
    mdiRefresh,
    mdiShieldCheckOutline,
    mdiStop,
    mdiTrayArrowDown,
  } from '@mdi/js';
  import { api, errorMessage } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import Progress from '../lib/components/Progress.svelte';
  import { pickFolder } from '../lib/folderPicker';
  import WifiSection from '../lib/phone/WifiSection.svelte';
  import { t } from '../lib/i18n';
  import { confirmDialog } from '../lib/stores/dialogs.svelte';
  import { jobs } from '../lib/stores/jobs.svelte';
  import { phone } from '../lib/stores/phone.svelte';
  import { router } from '../lib/stores/router.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import type { ImportPlan, ImportRecord } from '../lib/types';
  import { formatShortDateTime } from '../lib/utils/date';
  import { formatBytes } from '../lib/utils/format';

  void phone.init();

  let selectedId = $state<string | null>(null);
  let plan = $state<ImportPlan | null>(null);
  let planError = $state<string | null>(null);
  let recheck = $state(0);
  let starting = $state(false);
  let cancelling = $state(false);
  let undoing = $state<number | null>(null);

  const devices = $derived(phone.devices ?? []);
  const device = $derived(devices.find((d) => d.id === selectedId) ?? devices[0] ?? null);
  const status = $derived(phone.status);
  const running = $derived(status?.running ?? false);
  const showSummary = $derived(
    !!status && !running && !phone.summaryDismissed && (status.total > 0 || status.errors.length > 0),
  );
  /** Id of the selected device once it can be read; a plan is only requested then. */
  const readyId = $derived(device && device.ready && !device.locked ? device.id : null);

  /** 0..1, or `null` until the backend knows how much there is to copy. */
  const fraction = $derived.by(() => {
    if (!status) return null;
    if (status.totalBytes > 0) return status.doneBytes / status.totalBytes;
    return status.total > 0 ? status.done / status.total : null;
  });

  const spaceShort = $derived(!!plan && plan.newBytes > plan.freeBytes);
  const spaceTight = $derived(!!plan && !spaceShort && plan.newBytes > plan.freeBytes * 0.9);

  $effect(() => {
    const id = readyId;
    const destination = phone.destination;
    void phone.revision;
    void recheck;
    plan = null;
    planError = null;
    if (!id || running) return;
    let stale = false;
    api
      .phonePlanImport(id, destination)
      .then((p) => {
        if (!stale) plan = p;
      })
      .catch((e) => {
        if (!stale) planError = errorMessage(e);
      });
    return () => {
      stale = true;
    };
  });

  $effect(() => {
    if (!running) cancelling = false;
  });

  async function changeDestination() {
    const p = await pickFolder(t.phone.destinationDialog);
    if (p) phone.destination = p;
  }

  async function start() {
    if (!readyId) return;
    starting = true;
    await phone.start(readyId);
    starting = false;
  }

  async function cancel() {
    cancelling = true;
    await phone.cancel();
  }

  async function undo(rec: ImportRecord) {
    const ok = await confirmDialog({
      title: t.phone.undoTitle,
      body:
        t.phone.undoBody(rec.fileCount, rec.deviceName, formatShortDateTime(rec.startedAt)) +
        (rec.deviceName.includes('(Immich)') ? t.wifi.undoNote : ''),
      confirmLabel: t.trash.confirmButton,
      danger: true,
    });
    if (!ok) return;
    undoing = rec.id;
    try {
      const res = await phone.undo(rec.id);
      toasts.show(t.phone.undoDone(res.moved));
      if (res.errors.length) toasts.error(`${t.toast.emptyErrors(res.errors.length)}: ${res.errors[0]}`);
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      undoing = null;
    }
  }
</script>

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.phone.title}</h1>
  </div>

  <div class="card-stack">
    <h2 class="section-head">{t.wifi.usbSection}</h2>
    {#if phone.loadError}
      <section class="card">
        <h2 class="card-title">{t.phone.loadError}</h2>
        <p class="muted selectable">{phone.loadError}</p>
        <button class="btn" onclick={() => phone.refresh()}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
      </section>
    {:else if phone.devices === null}
      <section class="card center"><div class="spinner" role="status" aria-label={t.common.loading}></div></section>
    {:else if running && status}
      <section class="card">
        <h2 class="card-title">{t.phone.stage[status.stage]}…</h2>
        <Progress
          big
          value={fraction}
          label={t.phone.stage[status.stage]}
          text={t.phone.progress(status.done, status.total)}
        />
        <div class="line tabular">
          <span>{t.phone.progress(status.done, status.total)}</span>
          <span class="muted">
            {#if status.totalBytes > 0}{formatBytes(status.doneBytes)} / {formatBytes(status.totalBytes)}{/if}
            {#if jobs.etaText('import')}· {jobs.etaText('import')}{/if}
          </span>
        </div>
        {#if status.errors.length}
          <div class="notice warn"><Icon path={mdiAlertOutline} size={18} />{t.phone.errorCount(status.errors.length)}</div>
        {/if}
        <div class="notice warn"><Icon path={mdiCellphoneLock} size={18} />{t.phone.keepConnected}</div>
        <div class="actions">
          <button class="btn" disabled={cancelling} onclick={cancel}>
            <Icon path={mdiStop} size={20} />{cancelling ? t.phone.cancelling : t.phone.cancel}
          </button>
          <span class="muted small">{t.phone.cancelHint}</span>
        </div>
      </section>
    {:else if showSummary && status}
      <!-- Holds whether or not the backend counts failed items in `done`. -->
      {@const stopped = status.done < status.total}
      <section class="card">
        <h2 class="card-title">
          {#if stopped}
            <Icon path={mdiAlertOutline} size={22} />{t.phone.stoppedTitle}
          {:else if status.errors.length}
            <Icon path={mdiAlertOutline} size={22} />{t.phone.doneWithErrors}
          {:else}
            <span class="ok"><Icon path={mdiCheckCircleOutline} size={22} /></span>{t.phone.doneTitle}
          {/if}
        </h2>
        <p class="muted">{t.phone.processed(status.done, status.total, formatBytes(status.doneBytes))}</p>
        {#if status.errors.length}
          <details class="errors">
            <summary>{t.phone.errorCount(status.errors.length)}</summary>
            <ul class="error-list">
              {#each status.errors as err, i (i)}<li>{err}</li>{/each}
            </ul>
          </details>
        {/if}
        <div class="actions">
          <button class="btn primary" onclick={() => router.navigate('/photos')}>
            <Icon path={mdiImageMultipleOutline} size={20} />{t.phone.viewImported}
          </button>
          <button class="btn ghost" onclick={() => (phone.summaryDismissed = true)}>{t.phone.dismiss}</button>
        </div>
      </section>
    {:else if !device}
      <section class="card empty">
        <div class="art" aria-hidden="true">
          <Icon path={mdiCellphone} size={56} />
          <span class="cable"></span>
          <Icon path={mdiLaptop} size={72} />
        </div>
        <h2>{t.phone.noDevice}</h2>
        <ol class="steps">
          {#each t.phone.noDeviceSteps as step, i (i)}
            <li><span class="num">{i + 1}</span>{step}</li>
          {/each}
        </ol>
        <p class="muted small">{t.phone.noDeviceHint}</p>
      </section>
    {:else}
      <section class="card">
        {#if devices.length > 1}
          <div class="devices" role="radiogroup" aria-label={t.phone.chooseDevice}>
            {#each devices as d (d.id)}
              <button
                class="device-opt"
                class:on={d.id === device.id}
                role="radio"
                aria-checked={d.id === device.id}
                onclick={() => (selectedId = d.id)}
              >
                <Icon path={mdiCellphone} size={18} />{d.name}
              </button>
            {/each}
          </div>
        {/if}

        <div class="device">
          <span class="device-icon"><Icon path={device.locked ? mdiCellphoneLock : mdiCellphone} size={28} /></span>
          <div class="min0">
            <div class="device-name">{device.name}</div>
            {#if device.itemCount != null}
              <div class="muted small">{t.phone.onDevice(device.itemCount)}</div>
            {/if}
          </div>
        </div>

        {#if device.locked}
          <div class="notice warn tall">
            <Icon path={mdiCellphoneLock} size={20} />
            <div><strong>{t.phone.locked}</strong><br />{t.phone.lockedHint}</div>
          </div>
        {:else if !device.ready}
          <div class="notice tall">
            <div class="spinner tiny"></div>
            <div><strong>{t.phone.notReady}</strong><br />{t.phone.notReadyHint}</div>
          </div>
        {:else if planError}
          <div class="notice danger tall">
            <Icon path={mdiAlertOutline} size={20} />
            <div class="selectable"><strong>{t.phone.planError}</strong><br />{planError}</div>
          </div>
          <div class="actions">
            <button class="btn" onclick={() => recheck++}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
          </div>
        {:else if !plan}
          <div class="notice tall"><div class="spinner tiny"></div>{t.phone.planning}</div>
        {:else}
          <div class="headline">
            {#if plan.newItems > 0}
              {t.phone.newItems(plan.newItems, formatBytes(plan.newBytes))}
            {:else}
              {t.phone.nothingNew}
            {/if}
          </div>
          <div class="muted">
            {plan.newItems > 0 || plan.alreadyInLibrary === 0 ? '' : `${t.phone.nothingNewHint} `}{t.phone.alreadyInLibrary(
              plan.alreadyInLibrary,
            )}
          </div>

          <div class="dest">
            <Icon path={mdiFolderOutline} size={20} />
            <div class="min0 grow">
              <div class="muted small">{t.phone.destination}</div>
              <div class="mono path selectable" title={plan.destination}>{plan.destination}</div>
              <div class="muted small">{t.phone.free(formatBytes(plan.freeBytes))}</div>
            </div>
            {#if phone.destination}
              <button class="btn ghost" onclick={() => (phone.destination = null)}>{t.phone.useDefault}</button>
            {/if}
            <button class="btn" onclick={changeDestination}>{t.phone.changeDestination}</button>
          </div>

          {#if spaceShort}
            <div class="notice danger">
              <Icon path={mdiAlertOutline} size={18} />
              {t.phone.spaceShort(formatBytes(plan.newBytes), formatBytes(plan.freeBytes))}
            </div>
          {:else if spaceTight}
            <div class="notice warn">
              <Icon path={mdiAlertOutline} size={18} />
              {t.phone.spaceTight(formatBytes(plan.newBytes), formatBytes(plan.freeBytes))}
            </div>
          {/if}

          <div class="actions">
            <button class="btn primary big" disabled={plan.newItems === 0 || spaceShort || starting} onclick={start}>
              <Icon path={mdiTrayArrowDown} size={22} />{t.phone.importButton(plan.newItems)}
            </button>
            <button class="icon-btn" title={t.common.retry} aria-label={t.common.retry} onclick={() => recheck++}>
              <Icon path={mdiRefresh} size={20} />
            </button>
          </div>
        {/if}

        <p class="promise"><Icon path={mdiShieldCheckOutline} size={18} />{t.phone.neverDeletes}</p>
      </section>
    {/if}

    <h2 class="section-head">{t.wifi.section}</h2>
    <WifiSection />

    {#if !phone.loadError && phone.devices !== null}
      <h2 class="section-head">{t.phone.history}</h2>
      <section class="card">
        {#if phone.history.length === 0}
          <p class="muted">{t.phone.historyEmpty}</p>
        {:else}
          <ul class="history">
            {#each phone.history as rec (rec.id)}
              <li class:undone={rec.undone}>
                <div class="min0 grow">
                  <div class="rec-title">{formatShortDateTime(rec.startedAt)} · {rec.deviceName}</div>
                  <div class="muted small">{t.phone.historyItem(rec.fileCount, formatBytes(rec.bytes))}</div>
                </div>
                {#if rec.undone}
                  <span class="pill">{t.phone.undone}</span>
                {:else}
                  <button class="btn ghost danger-text" disabled={running || undoing !== null} onclick={() => undo(rec)}>
                    <Icon path={mdiDeleteOutline} size={18} />{t.phone.undo}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}
  </div>
</div>

<style>
  .section-head {
    margin: 12px 0 -4px;
    font-size: 16px;
    font-weight: 600;
  }
  .section-head:first-child {
    margin-top: 0;
  }
  p {
    margin: 0 0 12px;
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
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 16px;
  }
  .big {
    height: 48px;
    padding: 0 28px;
    font-size: 15px;
  }
  .notice {
    margin-top: 12px;
  }
  .notice.tall {
    padding: 14px 16px;
    align-items: center;
  }
  .spinner.tiny {
    width: 18px;
    height: 18px;
    border-width: 2px;
    flex: none;
  }

  /* no device */
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    padding: 40px 24px 28px;
  }
  .empty h2 {
    margin: 16px 0 12px;
    font-size: 18px;
  }
  .art {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 20px 32px;
    border-radius: 24px;
    background: var(--primary-soft);
    color: var(--primary);
  }
  .cable {
    width: 56px;
    border-top: 3px dashed currentColor;
    opacity: 0.6;
  }
  .steps {
    list-style: none;
    margin: 0 0 16px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
    text-align: left;
  }
  .steps li {
    display: flex;
    align-items: center;
    gap: 12px;
    font-size: 15px;
  }
  .num {
    flex: none;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--primary);
    color: var(--primary-fg);
    font-size: 13px;
    font-weight: 700;
  }

  /* device */
  .devices {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 16px;
  }
  .device-opt {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 14px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: transparent;
    cursor: pointer;
  }
  .device-opt.on {
    border-color: var(--primary);
    background: var(--primary-soft);
    color: var(--primary);
    font-weight: 600;
  }
  .device {
    display: flex;
    align-items: center;
    gap: 14px;
    margin-bottom: 16px;
  }
  .device-icon {
    width: 52px;
    height: 52px;
    border-radius: 16px;
    display: grid;
    place-items: center;
    background: var(--primary-soft);
    color: var(--primary);
    flex: none;
  }
  .device-name {
    font-size: 16px;
    font-weight: 600;
  }
  .headline {
    font-size: 22px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .dest {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 16px;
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
  .promise {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 20px 0 0;
    padding-top: 14px;
    border-top: 1px solid var(--border);
    font-size: 13px;
    color: var(--fg-muted);
  }

  /* running */
  .line {
    display: flex;
    justify-content: space-between;
    font-weight: 600;
    margin-bottom: 8px;
  }
  .line .muted {
    font-weight: 400;
  }
  .errors {
    margin-top: 4px;
  }

  /* history */
  .history {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 12px;
  }
  .history li {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 56px;
    padding: 8px 8px 8px 14px;
  }
  .history li + li {
    border-top: 1px solid var(--border);
  }
  .history li.undone .rec-title {
    color: var(--fg-muted);
    text-decoration: line-through;
  }
  .history .pill {
    margin-right: 8px;
  }
  .rec-title {
    font-weight: 500;
  }
</style>
