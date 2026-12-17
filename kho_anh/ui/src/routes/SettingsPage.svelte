<script lang="ts">
  import { mdiClose, mdiFolderOutline, mdiFolderPlusOutline, mdiRefresh, mdiCreationOutline } from '@mdi/js';
  import { errorMessage } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import { pickFolder } from '../lib/folderPicker';
  import { t } from '../lib/i18n';
  import { library } from '../lib/stores/library.svelte';
  import { theme, type ThemePref } from '../lib/stores/theme.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import { formatShortDateTime } from '../lib/utils/date';
  import { formatBytes } from '../lib/utils/format';

  let draft = $state<string[]>([...library.roots]);
  let pasted = $state('');
  let saving = $state(false);

  const dirty = $derived(
    draft.length !== library.roots.length || draft.some((r, i) => r !== library.roots[i]),
  );
  const status = $derived(library.status);
  const ml = $derived(library.ml);
  const pct = $derived(status && status.total > 0 ? (status.done / status.total) * 100 : 0);

  function addRoot(path: string) {
    const p = path.trim();
    if (p && !draft.includes(p)) draft = [...draft, p];
  }

  async function browse() {
    const p = await pickFolder();
    if (p) addRoot(p);
  }

  async function save() {
    saving = true;
    try {
      await library.setRoots(draft);
      toasts.show(t.toast.rootsSaved);
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      saving = false;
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
            <button
              class="icon-btn"
              title={t.settings.remove}
              aria-label={t.settings.remove}
              onclick={() => (draft = draft.filter((r) => r !== root))}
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

      <div class="row actions">
        {#if dirty}
          <button class="btn primary" disabled={saving} onclick={save}>{t.settings.saveAndScan}</button>
        {/if}
        <button
          class="btn"
          disabled={!library.roots.length || status?.running || dirty}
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
              {#if status.total > 0}
                <span class="muted">
                  {status.done.toLocaleString(t.locale)} / {status.total.toLocaleString(t.locale)}
                </span>
              {/if}
            </div>
            <div class="progress"><div style="width: {pct}%"></div></div>
          {/if}
          <div class="muted small">
            {t.settings.assets(status.assetCount)} ·
            {status.lastIndexedAt
              ? t.settings.lastIndexed(formatShortDateTime(status.lastIndexedAt))
              : t.settings.neverIndexed}
          </div>
        </div>
      {/if}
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
            <div class="progress">
              <div style="width: {ml.totalBytes ? (ml.downloadedBytes / ml.totalBytes) * 100 : 0}%"></div>
            </div>
          {/if}
          {#if ml.preparing}
            <div class="muted small">{t.settings.aiPreparing}</div>
          {/if}
          {#if ml.modelsReady && ml.total > 0}
            <div class="muted small">{t.settings.aiClip(ml.clipDone, ml.total)}</div>
            <div class="progress"><div style="width: {(ml.clipDone / ml.total) * 100}%"></div></div>
            <div class="muted small">{t.settings.aiFaces(ml.facesDone, ml.total)}</div>
            <div class="progress"><div style="width: {(ml.facesDone / ml.total) * 100}%"></div></div>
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
        <div class="spinner"></div>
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
