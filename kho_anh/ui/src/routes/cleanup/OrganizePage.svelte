<script lang="ts">
  import {
    mdiAlertOutline,
    mdiCheckCircleOutline,
    mdiFolderMoveOutline,
    mdiHistory,
    mdiRefresh,
    mdiShieldCheckOutline,
    mdiStop,
    mdiTableEye,
    mdiUndoVariant,
  } from '@mdi/js';
  import { untrack } from 'svelte';
  import { api, errorMessage } from '../../lib/api';
  import Pager from '../../lib/cleanup/Pager.svelte';
  import PathText from '../../lib/cleanup/PathText.svelte';
  import Icon from '../../lib/components/Icon.svelte';
  import { t } from '../../lib/i18n';
  import { emitChange } from '../../lib/stores/changes';
  import { cleanup } from '../../lib/stores/cleanup.svelte';
  import { confirmDialog } from '../../lib/stores/dialogs.svelte';
  import { library } from '../../lib/stores/library.svelte';
  import { toasts } from '../../lib/stores/toasts.svelte';
  import type { OrganizeItem, OrganizeLayout, OrganizeOptions, OrganizePlan, OrganizeRecord } from '../../lib/types';
  import { formatShortDateTime } from '../../lib/utils/date';
  import { formatBytes } from '../../lib/utils/format';

  const LAYOUTS: OrganizeLayout[] = ['year', 'yearMonth', 'yearMonthDay'];
  const PAGE_SIZE = 50;

  let layout = $state<OrganizeLayout>('yearMonth');
  let rootIndex = $state(0);
  let undatedFolder = $state(t.cleanup.organize.undatedDefault);
  let includeVideos = $state(true);

  /** The backend's last plan, shown exactly as it will be applied. Cleared whenever an option changes. */
  let plan = $state<OrganizePlan | null>(null);
  let planning = $state(false);
  /** Backend refusal (drive offline, another job running); blocks apply until a plan succeeds again. */
  let blockError = $state<{ title: string; message: string } | null>(null);
  let items = $state<OrganizeItem[] | null>(null);
  let itemsError = $state<string | null>(null);
  let itemsPage = $state(0);
  let applying = $state(false);
  let stopping = $state(false);
  let justFinished = $state(false);
  /** Whether a stopped or failed last run is still worth showing; a new preview dismisses it. */
  let showOutcome = $state(true);
  /** The options the plan on screen was made for, to tell a real option change from restoring them. */
  let planKey: string | null = null;
  let history = $state<OrganizeRecord[] | null>(null);
  let historyError = $state<string | null>(null);
  let undoing = $state<number | null>(null);
  let planToken = 0;

  void cleanup.init();
  void loadHistory();
  void restorePlan();

  const roots = $derived(library.roots);
  const status = $derived(cleanup.status);
  const running = $derived(cleanup.runningTool === 'organize');
  const otherTool = $derived(cleanup.runningTool && cleanup.runningTool !== 'organize' ? cleanup.runningTool : null);
  const indexing = $derived(library.status?.running ?? false);
  const pct = $derived(status && status.total > 0 ? (status.done / status.total) * 100 : 0);
  const folderValid = $derived(undatedFolder.trim() !== '' && !/[/:]/.test(undatedFolder));
  const outcome = $derived(showOutcome ? cleanup.outcome('organize') : null);
  const busyReason = $derived(
    otherTool ? t.cleanup.otherRunning(t.cleanup.tool[otherTool]) : indexing ? t.cleanup.indexRunning : null,
  );

  function options(): OrganizeOptions {
    return {
      layout,
      root: rootIndex === 0 ? null : (roots[rootIndex] ?? null),
      undatedFolder: undatedFolder.trim(),
      includeVideos,
    };
  }

  // Any option change invalidates the plan on screen: what is applied must be what was reviewed.
  $effect(() => {
    const key = JSON.stringify(options());
    untrack(() => {
      if (key !== planKey) dropPlan();
    });
  });

  /** Brings back the plan previewed before leaving the page or closing the app, as the index stands now. */
  async function restorePlan() {
    const token = planToken;
    try {
      const last = await api.organizeLastPlan();
      cleanup.counts.organize = last ? last.plan.toMove : null;
      if (!last || token !== planToken || plan || planning || cleanup.runningTool) return;
      const index = last.options.root ? roots.indexOf(last.options.root) : 0;
      // The folder list is not loaded, or the plan is for a folder no longer in the library.
      if (index < 0) return;
      layout = last.options.layout;
      rootIndex = index;
      undatedFolder = last.options.undatedFolder;
      includeVideos = last.options.includeVideos;
      planKey = JSON.stringify(options());
      plan = last.plan;
    } catch {
      // Optional: the user can preview again.
    }
  }

  // An organize run ended (also when it was started before this page opened).
  let seenRevision = cleanup.revision.organize;
  $effect(() => {
    const rev = cleanup.revision.organize;
    if (rev === seenRevision) return;
    seenRevision = rev;
    untrack(() => {
      dropPlan();
      // An undo reports through the same status; it shows its own toast instead.
      justFinished = lastStage !== 'undoing';
      showOutcome = justFinished;
      lastStage = '';
      applying = false;
      void loadHistory();
    });
  });

  let lastStage = '';
  $effect(() => {
    if (running && status) lastStage = status.stage;
    else stopping = false;
  });

  $effect(() => {
    const p = itemsPage;
    if (!plan || plan.toMove === 0) return;
    let stale = false;
    itemsError = null;
    api
      .organizePlanItems(p * PAGE_SIZE, PAGE_SIZE)
      .then((list) => {
        if (!stale) items = list;
      })
      .catch((e) => {
        if (!stale) itemsError = errorMessage(e);
      });
    return () => {
      stale = true;
    };
  });

  function dropPlan() {
    planToken++;
    planKey = null;
    plan = null;
    items = null;
    itemsPage = 0;
    planning = false;
    cleanup.counts.organize = null;
  }

  async function makePlan() {
    dropPlan();
    const token = planToken;
    planning = true;
    justFinished = false;
    showOutcome = false;
    blockError = null;
    try {
      const wanted = options();
      const p = await api.organizePlan(wanted);
      if (token !== planToken) return;
      planKey = JSON.stringify(wanted);
      plan = p;
      cleanup.counts.organize = p.toMove;
    } catch (e) {
      if (token === planToken) blockError = { title: t.cleanup.organize.planError, message: errorMessage(e) };
    } finally {
      if (token === planToken) planning = false;
    }
  }

  async function apply() {
    if (!plan) return;
    const ok = await confirmDialog({
      title: t.cleanup.organize.confirmTitle(plan.toMove),
      body: t.cleanup.organize.confirmBody(plan.toMove, formatBytes(plan.bytes)),
      confirmLabel: t.cleanup.organize.confirmButton,
    });
    if (!ok || !plan) return;
    applying = true;
    try {
      await cleanup.applyOrganize();
    } catch (e) {
      blockError = { title: t.cleanup.organize.applyError, message: errorMessage(e) };
    } finally {
      applying = false;
    }
  }

  async function stop() {
    stopping = true;
    await cleanup.stop();
  }

  async function loadHistory() {
    try {
      history = await api.organizeHistory();
      historyError = null;
    } catch (e) {
      historyError = errorMessage(e);
    }
  }

  async function undo(rec: OrganizeRecord) {
    const ok = await confirmDialog({
      title: t.cleanup.organize.undoTitle,
      body: t.cleanup.organize.undoBody(rec.moved, formatShortDateTime(rec.startedAt)),
      confirmLabel: t.cleanup.organize.undo,
    });
    if (!ok) return;
    undoing = rec.id;
    try {
      const res = await api.organizeUndo(rec.id);
      toasts.show(t.cleanup.organize.undoDone(res.moved));
      if (res.errors.length) toasts.error(`${t.cleanup.organize.undoErrors(res.errors.length)}: ${res.errors[0]}`);
      dropPlan();
      justFinished = false;
      showOutcome = false;
      emitChange({ type: 'reload' });
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      undoing = null;
      void loadHistory();
    }
  }
</script>

{#snippet blocked()}
  {#if blockError}
    <div class="notice danger tall" role="alert">
      <Icon path={mdiAlertOutline} size={20} />
      <div class="selectable"><strong>{blockError.title}</strong><br />{blockError.message}</div>
    </div>
  {/if}
{/snippet}

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.cleanup.organize.title}</h1>
  </div>

  <div class="card-stack">
    <section class="card safety">
      <h2 class="card-title"><Icon path={mdiShieldCheckOutline} size={22} />{t.cleanup.organize.safetyTitle}</h2>
      <ul>
        {#each t.cleanup.organize.safety as line, i (i)}<li>{line}</li>{/each}
      </ul>
    </section>

    {#if cleanup.loadError}
      <section class="card">
        <h2 class="card-title">{t.cleanup.statusError}</h2>
        <p class="muted selectable">{cleanup.loadError}</p>
        <button class="btn" onclick={() => cleanup.refresh()}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
      </section>
    {:else if running && status}
      <section class="card">
        <h2 class="card-title">{t.cleanup.stage[status.stage] ?? (status.stage || t.cleanup.organize.running)}…</h2>
        <div class="progress big"><div style="width: {pct}%"></div></div>
        <div class="line">
          <span>{status.total > 0 ? t.cleanup.progress(status.done, status.total) : ''}</span>
        </div>
        <p class="muted small">{t.cleanup.organize.keepDrive}</p>
        <div class="actions">
          <button class="btn" disabled={stopping} onclick={stop}>
            <Icon path={mdiStop} size={18} />{stopping ? t.cleanup.stopping : t.cleanup.stop}
          </button>
        </div>
      </section>
    {:else}
      {#if outcome}
        <div class="notice {outcome.error ? 'danger' : 'warn'} tall" role="alert">
          <Icon path={mdiAlertOutline} size={20} />
          <div class="selectable">
            <strong>{outcome.stopped ? t.cleanup.organize.stoppedTitle : t.cleanup.organize.failedTitle}</strong>
            {#if outcome.error}<br />{outcome.error}<br />{t.cleanup.organize.failedHint}{/if}
            {#if outcome.stopped}<br />{t.cleanup.organize.stoppedHint}{/if}
          </div>
        </div>
      {:else if justFinished}
        <div class="notice ok tall">
          <Icon path={mdiCheckCircleOutline} size={20} />
          <div>
            <strong>{t.cleanup.organize.finished}</strong>
            {#if history?.[0] && !history[0].undone}<br />{t.cleanup.organize.done(history[0].moved)}{/if}
          </div>
        </div>
      {/if}

      <section class="card">
        <h2 class="card-title">{t.cleanup.organize.options}</h2>
        <p class="muted">{t.cleanup.organize.intro}</p>
        <div class="options">
          <div class="option plain">
            <div class="grow"><div class="opt-title">{t.cleanup.organize.layout}</div></div>
            <div class="segmented" role="radiogroup" aria-label={t.cleanup.organize.layout}>
              {#each LAYOUTS as l (l)}
                <button role="radio" aria-checked={layout === l} class:on={layout === l} onclick={() => (layout = l)}>
                  {t.cleanup.organize.layouts[l]}
                </button>
              {/each}
            </div>
          </div>
          <div class="option plain">
            <div class="grow">
              <div class="opt-title">{t.cleanup.organize.root}</div>
              <div class="muted small">{t.cleanup.organize.rootHint}</div>
            </div>
            {#if roots.length > 1}
              <select class="input mono" aria-label={t.cleanup.organize.root} bind:value={rootIndex}>
                {#each roots as r, i (r)}<option value={i}>{r}</option>{/each}
              </select>
            {:else}
              <span class="root"><PathText path={roots[0] ?? ''} /></span>
            {/if}
          </div>
          <label class="option">
            <div class="grow">
              <div class="opt-title">{t.cleanup.organize.undated}</div>
              <div class="small" class:muted={folderValid} class:bad={!folderValid}>
                {folderValid ? t.cleanup.organize.undatedHint : t.cleanup.organize.undatedInvalid}
              </div>
            </div>
            <input class="input folder" bind:value={undatedFolder} aria-invalid={!folderValid} />
          </label>
          <label class="option">
            <div class="grow">
              <div class="opt-title">{t.cleanup.organize.includeVideos}</div>
              <div class="muted small">{t.cleanup.organize.includeVideosHint}</div>
            </div>
            <input class="switch" type="checkbox" role="switch" bind:checked={includeVideos} />
          </label>
        </div>
        <div class="actions">
          <button class="btn {plan ? '' : 'primary'}" disabled={planning || !folderValid || applying} onclick={makePlan}>
            <Icon path={mdiTableEye} size={20} />{plan ? t.cleanup.organize.previewAgain : t.cleanup.organize.preview}
          </button>
          <span class="muted small">{planning ? t.cleanup.organize.planning : t.cleanup.organize.planHint}</span>
        </div>
        {#if !plan}{@render blocked()}{/if}
      </section>

      {#if plan}
        <section class="card">
          <h2 class="card-title">{t.cleanup.organize.planTitle}</h2>
          <div class="stats">
            <div class="stat main"><span>{t.cleanup.organize.toMove}</span><strong>{plan.toMove.toLocaleString(t.locale)}</strong></div>
            <div class="stat"><span>{t.cleanup.organize.alreadyInPlace}</span><strong>{plan.alreadyInPlace.toLocaleString(t.locale)}</strong></div>
            <div class="stat"><span>{t.cleanup.organize.undatedCount}</span><strong>{plan.undated.toLocaleString(t.locale)}</strong></div>
            <div class="stat"><span>{t.cleanup.organize.conflictsRenamed}</span><strong>{plan.conflictsRenamed.toLocaleString(t.locale)}</strong></div>
            <div class="stat"><span>{t.cleanup.organize.bytes}</span><strong>{formatBytes(plan.bytes)}</strong></div>
            {#if plan.identicalSkipped > 0}
              <div class="stat"><span>{t.cleanup.organize.identicalSkipped}</span><strong>{plan.identicalSkipped.toLocaleString(t.locale)}</strong></div>
            {/if}
          </div>

          {#if plan.toMove === 0}
            <div class="notice ok"><Icon path={mdiCheckCircleOutline} size={18} />{t.cleanup.organize.nothingToMove}</div>
          {:else}
            {#if itemsError}
              <div class="notice danger"><Icon path={mdiAlertOutline} size={18} />{t.cleanup.organize.itemsError}: {itemsError}</div>
            {:else if items === null}
              <div class="center"><div class="spinner"></div></div>
            {:else}
              <div class="table-wrap">
                <table>
                  <thead>
                    <tr><th>{t.cleanup.organize.from}</th><th>{t.cleanup.organize.to}</th><th class="src">{t.cleanup.organize.dateSource}</th></tr>
                  </thead>
                  <tbody>
                    {#each items as it (it.id)}
                      <tr>
                        <td><PathText path={it.from} /></td>
                        <td><PathText path={it.to} /></td>
                        <td class="src muted">
                          {it.dateSource
                            ? ((t.info.dateSource as Record<string, string>)[it.dateSource] ?? it.dateSource)
                            : t.cleanup.organize.noDateSource}
                        </td>
                      </tr>
                    {/each}
                  </tbody>
                </table>
              </div>
            {/if}
            <Pager page={itemsPage} total={plan.toMove} pageSize={PAGE_SIZE} onchange={(p) => (itemsPage = p)} />

            {#if busyReason}
              <div class="notice warn"><Icon path={mdiAlertOutline} size={18} />{busyReason}</div>
            {/if}
            {@render blocked()}
            <div class="actions">
              <button class="btn primary big" disabled={applying || !!blockError || !!busyReason || undoing !== null} onclick={apply}>
                <Icon path={mdiFolderMoveOutline} size={22} />{t.cleanup.organize.apply(plan.toMove)}
              </button>
            </div>
          {/if}
        </section>
      {/if}
    {/if}

    <section class="card">
      <h2 class="card-title"><Icon path={mdiHistory} size={20} />{t.cleanup.organize.history}</h2>
      {#if historyError}
        <p class="muted selectable">{t.cleanup.organize.historyError}: {historyError}</p>
        <button class="btn" onclick={loadHistory}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
      {:else if history === null}
        <div class="center"><div class="spinner"></div></div>
      {:else if history.length === 0}
        <p class="muted">{t.cleanup.organize.historyEmpty}</p>
      {:else}
        <ul class="history">
          {#each history as rec (rec.id)}
            <li class:undone={rec.undone}>
              <div class="min0 grow">
                <div class="rec-title">{formatShortDateTime(rec.startedAt)} · {t.cleanup.organize.historyItem(rec.moved)}</div>
                <PathText path={rec.root} />
              </div>
              {#if rec.undone}
                <span class="pill">{t.cleanup.organize.undone}</span>
              {:else}
                <button
                  class="btn ghost"
                  disabled={!!cleanup.runningTool || indexing || applying || undoing !== null}
                  onclick={() => undo(rec)}
                >
                  <Icon path={mdiUndoVariant} size={18} />{t.cleanup.organize.undo}
                </button>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  </div>
</div>

<style>
  p {
    margin: 0 0 12px;
  }
  .card-stack {
    max-width: 920px;
  }
  .min0 {
    min-width: 0;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .center {
    display: grid;
    place-items: center;
    min-height: 120px;
  }
  .safety {
    background: var(--primary-soft);
    border-color: transparent;
  }
  .safety .card-title {
    color: var(--primary);
  }
  .safety ul {
    margin: 8px 0 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 15px;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 12px;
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
  .bad {
    color: var(--danger);
  }

  .options {
    border: 1px solid var(--border);
    border-radius: 12px;
  }
  .option {
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 60px;
    padding: 8px 14px;
    cursor: pointer;
  }
  .option.plain {
    cursor: default;
  }
  .option + .option {
    border-top: 1px solid var(--border);
  }
  .opt-title {
    font-weight: 500;
  }
  .folder {
    width: 220px;
    height: 36px;
  }
  select.input {
    max-width: 360px;
    height: 36px;
  }
  .root {
    max-width: 360px;
    min-width: 0;
  }
  .segmented {
    display: inline-flex;
    padding: 3px;
    border-radius: 999px;
    background: var(--bg-muted);
    flex: none;
  }
  .segmented button {
    height: 32px;
    padding: 0 14px;
    border: 0;
    border-radius: 999px;
    background: transparent;
    cursor: pointer;
    font-weight: 500;
    color: var(--fg-muted);
    white-space: nowrap;
  }
  .segmented button.on {
    background: var(--bg-elevated);
    color: var(--primary);
    font-weight: 600;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.18);
  }
  .switch {
    appearance: none;
    -webkit-appearance: none;
    flex: none;
    width: 40px;
    height: 24px;
    margin: 0;
    border-radius: 999px;
    background: var(--fg-subtle);
    position: relative;
    cursor: pointer;
    transition: background 0.15s;
  }
  .switch::after {
    content: '';
    position: absolute;
    top: 3px;
    left: 3px;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: #fff;
    transition: transform 0.15s;
  }
  .switch:checked {
    background: var(--primary);
  }
  .switch:checked::after {
    transform: translateX(16px);
  }

  .stats {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 8px;
    margin: 12px 0;
  }
  .stat {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--bg-muted);
    font-size: 12px;
    color: var(--fg-muted);
  }
  .stat strong {
    font-size: 18px;
    color: var(--fg);
    font-variant-numeric: tabular-nums;
  }
  .stat.main {
    background: var(--primary-soft);
  }
  .stat.main strong {
    color: var(--primary);
  }
  .table-wrap {
    border: 1px solid var(--border);
    border-radius: 12px;
    overflow: hidden;
    margin-bottom: 12px;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    table-layout: fixed;
  }
  th {
    text-align: left;
    font-size: 12px;
    font-weight: 600;
    color: var(--fg-muted);
    background: var(--bg-muted);
  }
  th,
  td {
    padding: 7px 12px;
    overflow: hidden;
  }
  tbody tr + tr td {
    border-top: 1px solid var(--border);
  }
  .src {
    width: 150px;
    font-size: 12px;
    white-space: nowrap;
  }

  .progress.big {
    height: 10px;
    margin: 12px 0 8px;
  }
  .line {
    font-weight: 600;
    margin-bottom: 8px;
    font-variant-numeric: tabular-nums;
  }

  .history {
    list-style: none;
    margin: 8px 0 0;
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
