<script lang="ts">
  import {
    mdiAlertOutline,
    mdiCellphoneWireless,
    mdiContentCopy,
    mdiFolderOutline,
    mdiInformationOutline,
    mdiRefresh,
  } from '@mdi/js';
  import { errorMessage } from '../api';
  import Icon from '../components/Icon.svelte';
  import Progress from '../components/Progress.svelte';
  import { pickFolder } from '../folderPicker';
  import { t } from '../i18n';
  import { confirmDialog } from '../stores/dialogs.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import { wifi } from '../stores/wifi.svelte';
  import type { WifiDevice, WifiSettings } from '../types';
  import { formatShortDateTime } from '../utils/date';
  import WifiAccountDialog from './WifiAccountDialog.svelte';

  void wifi.refresh();

  const MIN_PORT = 1024;
  const MAX_PORT = 65535;

  let accountOpen = $state(false);
  let busy = $state(false);
  let portText = $state('');

  const status = $derived(wifi.status);
  const receiving = $derived(status?.receiving ?? null);
  const active = $derived(!!receiving && (receiving.active > 0 || receiving.indexing));
  const port = $derived(Number(portText));
  const portValid = $derived(Number.isInteger(port) && port >= MIN_PORT && port <= MAX_PORT);

  $effect(() => {
    if (status) portText = String(status.port);
  });

  const stateText = $derived.by(() => {
    if (!status || !status.enabled) return t.wifi.stateOff;
    if (status.running) return t.wifi.stateRunning;
    if (!status.ownerEmail) return t.wifi.stateNoAccount;
    if (!status.destinationPath) return t.wifi.stateNoLibrary;
    return t.wifi.stateFailed;
  });

  /** Applies a settings change; a refusal is shown and the controls fall back to the stored values. */
  async function change(patch: Partial<WifiSettings>) {
    busy = true;
    try {
      await wifi.change(patch);
    } catch (e) {
      toasts.error(errorMessage(e));
      if (status) portText = String(status.port);
    } finally {
      busy = false;
    }
  }

  async function copy(address: string) {
    try {
      await navigator.clipboard.writeText(address);
      toasts.show(t.wifi.copied);
    } catch {
      toasts.error(t.wifi.copyFailed);
    }
  }

  async function chooseDestination() {
    const folder = await pickFolder(t.phone.destinationDialog);
    if (folder) await change({ destination: folder });
  }

  async function revoke(device: WifiDevice) {
    const ok = await confirmDialog({
      title: t.wifi.revokeTitle,
      body: t.wifi.revokeBody(device.name),
      confirmLabel: t.wifi.revokeButton,
      danger: true,
    });
    if (!ok) return;
    try {
      await wifi.revoke(device.id);
      toasts.show(t.wifi.revoked);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function revokeAll() {
    const ok = await confirmDialog({
      title: t.wifi.revokeAllTitle,
      body: t.wifi.revokeAllBody,
      confirmLabel: t.wifi.revokeButton,
      danger: true,
    });
    if (!ok) return;
    try {
      await wifi.revokeAll();
      toasts.show(t.wifi.revoked);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
</script>

{#if wifi.loadError && !status}
  <section class="card">
    <h2 class="card-title">{t.wifi.loadError}</h2>
    <p class="muted selectable">{wifi.loadError}</p>
    <button class="btn" onclick={() => wifi.refresh()}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
  </section>
{:else if !status}
  <section class="card center"><div class="spinner" role="status" aria-label={t.common.loading}></div></section>
{:else}
  <section class="card">
    <p class="muted intro">{t.wifi.intro}</p>
    <div class="option-list">
      <label class="option">
        <span class="lead"><Icon path={mdiCellphoneWireless} size={22} /></span>
        <div class="grow">
          <div class="opt-title">{t.wifi.enable}</div>
          <div class="muted small" aria-live="polite">{stateText}</div>
        </div>
        <input
          class="switch"
          type="checkbox"
          role="switch"
          checked={status.enabled}
          disabled={busy}
          onchange={(e) => change({ enabled: e.currentTarget.checked })}
        />
      </label>
      <div class="option plain">
        <div class="grow">
          <div class="opt-title">{t.wifi.account}</div>
          <div class="muted small selectable">{status.ownerEmail ?? t.wifi.accountHint}</div>
        </div>
        <button class="btn" onclick={() => (accountOpen = true)}>
          {status.ownerEmail ? t.wifi.changePassword : t.wifi.setAccount}
        </button>
      </div>
    </div>

    {#if status.enabled && status.error}
      <div class="notice danger selectable" role="alert"><Icon path={mdiAlertOutline} size={20} />{status.error}</div>
    {/if}
    {#if status.running && status.notice}
      <div class="notice warn"><Icon path={mdiAlertOutline} size={20} />{status.notice}</div>
    {/if}

    {#if status.running}
      <div class="address">
        <div class="muted small">{t.wifi.address}</div>
        {#if status.addresses.length === 0}
          <div class="notice warn"><Icon path={mdiAlertOutline} size={20} />{t.wifi.noAddress}</div>
        {:else}
          <div class="address-row">
            <span class="mono main selectable">{status.addresses[0]}</span>
            <button class="btn" onclick={() => copy(status.addresses[0])}>
              <Icon path={mdiContentCopy} size={18} />{t.wifi.copy}
            </button>
          </div>
          <div class="muted small">{status.allInterfaces ? t.wifi.addressHint : t.wifi.localOnlyAddress}</div>
          {#if status.addresses.length > 1}
            <details class="more">
              <summary>{t.wifi.otherAddresses}</summary>
              <ul class="row-list">
                {#each status.addresses.slice(1) as address (address)}
                  <li>
                    <span class="mono grow selectable">{address}</span>
                    <button class="btn ghost" onclick={() => copy(address)}>
                      <Icon path={mdiContentCopy} size={18} />{t.wifi.copy}
                    </button>
                  </li>
                {/each}
              </ul>
            </details>
          {/if}
        {/if}
      </div>
    {/if}

    {#if active && receiving}
      <div class="run">
        <Progress
          value={null}
          label={receiving.active > 0 ? t.wifi.receiving : t.wifi.indexing}
          text={t.wifi.receivedCount(receiving.stored)}
        />
        <div class="line tabular">
          <span>{receiving.active > 0 ? t.wifi.receiving : t.wifi.indexing}</span>
          <span class="muted">{t.wifi.receivedCount(receiving.stored)}</span>
        </div>
      </div>
    {/if}
    {#if receiving && receiving.stored + receiving.duplicates + receiving.failed > 0}
      <p class="muted small tabular">{t.wifi.runSummary(receiving.stored, receiving.duplicates, receiving.failed)}</p>
    {/if}

    {#if status.ownerEmail}
      <h3 class="sub">{t.wifi.devices}</h3>
      {#if status.devices.length === 0}
        <p class="muted small">{t.wifi.devicesEmpty}</p>
      {:else}
        <ul class="row-list">
          {#each status.devices as device (device.id)}
            <li>
              <div class="grow min0">
                <div class="opt-title">{device.name}</div>
                <div class="muted small">
                  {t.wifi.lastSeen(formatShortDateTime(device.lastSeenAt))}{device.appVersion
                    ? ` · ${t.wifi.appVersion(device.appVersion)}`
                    : ''}
                </div>
              </div>
              {#if device.online}<span class="pill ok">{t.wifi.online}</span>{/if}
              <button class="btn ghost danger-text" onclick={() => revoke(device)}>{t.wifi.revoke}</button>
            </li>
          {/each}
        </ul>
        {#if status.devices.length > 1}
          <div class="actions">
            <button class="btn ghost danger-text" onclick={revokeAll}>{t.wifi.revokeAll}</button>
          </div>
        {/if}
      {/if}
      <p class="muted small last">
        {t.wifi.lastUpload}:
        {status.lastUpload
          ? t.wifi.lastUploadValue(
              status.lastUpload.fileName,
              status.lastUpload.deviceName,
              formatShortDateTime(status.lastUpload.at),
            )
          : t.wifi.lastUploadNone}
      </p>
    {/if}
  </section>

  <section class="card">
    <h2 class="card-title">{t.wifi.stepsTitle}</h2>
    <ol class="steps">
      {#each t.wifi.steps as step, i (i)}<li>{step}</li>{/each}
    </ol>
    <h3 class="sub"><Icon path={mdiInformationOutline} size={18} />{t.wifi.cautionsTitle}</h3>
    <ul class="cautions">
      {#each t.wifi.cautions as caution, i (i)}<li>{caution}</li>{/each}
      <li>{t.wifi.untested}</li>
    </ul>
  </section>

  <section class="card">
    <h2 class="card-title">{t.wifi.options}</h2>
    <div class="option-list">
      <div class="option plain">
        <span class="lead"><Icon path={mdiFolderOutline} size={22} /></span>
        <div class="grow">
          <div class="opt-title">{t.wifi.destination}</div>
          <div class="mono path selectable" title={status.destinationPath ?? ''}>
            {status.destinationPath ?? t.wifi.destinationNone}
          </div>
          <div class="muted small">{t.wifi.destinationHint}</div>
        </div>
        {#if status.destination}
          <button class="btn ghost" disabled={busy} onclick={() => change({ destination: null })}>
            {t.phone.useDefault}
          </button>
        {/if}
        <button class="btn" disabled={busy} onclick={chooseDestination}>{t.phone.changeDestination}</button>
      </div>
      <form
        class="option plain"
        onsubmit={(e) => {
          e.preventDefault();
          if (portValid && port !== status.port) void change({ port });
        }}
      >
        <label class="grow" for="wifi-port">
          <div class="opt-title">{t.wifi.port}</div>
          <div class="muted small">{portValid ? t.wifi.portHint : t.wifi.portInvalid}</div>
        </label>
        <input
          id="wifi-port"
          class="input port tabular"
          inputmode="numeric"
          autocomplete="off"
          aria-invalid={!portValid}
          bind:value={portText}
        />
        <button class="btn" type="submit" disabled={busy || !portValid || port === status.port}>
          {t.wifi.portSave}
        </button>
      </form>
      <div class="option plain">
        <div class="grow">
          <div class="opt-title">{t.wifi.scope}</div>
          <div class="muted small">{t.wifi.scopeHint}</div>
        </div>
        <div class="segmented" role="radiogroup" aria-label={t.wifi.scope}>
          <button
            role="radio"
            aria-checked={status.allInterfaces}
            class:on={status.allInterfaces}
            disabled={busy}
            onclick={() => !status.allInterfaces && change({ allInterfaces: true })}
          >
            {t.wifi.scopeAll}
          </button>
          <button
            role="radio"
            aria-checked={!status.allInterfaces}
            class:on={!status.allInterfaces}
            disabled={busy}
            onclick={() => status.allInterfaces && change({ allInterfaces: false })}
          >
            {t.wifi.scopeLocal}
          </button>
        </div>
      </div>
    </div>
  </section>
{/if}

{#if accountOpen}
  <WifiAccountDialog onclose={() => (accountOpen = false)} />
{/if}

<style>
  .center {
    display: flex;
    justify-content: center;
    padding: 40px;
  }
  .intro {
    margin: 0 0 14px;
    max-width: 70ch;
  }
  .lead {
    display: flex;
    color: var(--fg-muted);
  }
  .min0 {
    min-width: 0;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .notice {
    margin-top: 12px;
  }
  .address {
    margin-top: 18px;
  }
  .address-row {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 4px 0 6px;
  }
  .main {
    flex: 1;
    min-width: 0;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .more {
    margin-top: 8px;
  }
  .more > summary {
    cursor: pointer;
    padding: 6px 4px;
    font-size: 13px;
    color: var(--fg-muted);
    border-radius: 8px;
  }
  .more .row-list {
    margin-top: 6px;
  }
  .run {
    margin-top: 18px;
  }
  .line {
    display: flex;
    justify-content: space-between;
    font-weight: 600;
    margin-top: 8px;
  }
  .line .muted {
    font-weight: 400;
  }
  .sub {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 20px 0 8px;
    font-size: 14px;
    font-weight: 600;
  }
  .last {
    margin: 12px 0 0;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    margin-top: 8px;
  }
  .steps,
  .cautions {
    margin: 0;
    padding-left: 22px;
    max-width: 70ch;
  }
  .steps li,
  .cautions li {
    margin: 6px 0;
  }
  .cautions {
    font-size: 13px;
    color: var(--fg-muted);
  }
  .path {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
  }
  .port {
    width: 96px;
    text-align: right;
  }
</style>
