<script lang="ts">
  import { mdiAlertOutline, mdiCheckCircleOutline, mdiRefresh, mdiShieldCheckOutline } from '@mdi/js';
  import { untrack } from 'svelte';
  import { api, errorMessage } from '../../lib/api';
  import OrganizeHistory from '../../lib/cleanup/organize/OrganizeHistory.svelte';
  import OrganizeOptionsCard from '../../lib/cleanup/organize/OrganizeOptionsCard.svelte';
  import OrganizePlanCard from '../../lib/cleanup/organize/OrganizePlanCard.svelte';
  import OrganizeProgress from '../../lib/cleanup/organize/OrganizeProgress.svelte';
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
      <section class="card" role="alert">
        <h2 class="card-title">{t.cleanup.statusError}</h2>
        <p class="muted selectable">{cleanup.loadError}</p>
        <button class="btn" onclick={() => cleanup.refresh()}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
      </section>
    {:else if running && status}
      <OrganizeProgress {status} {stopping} onstop={stop} />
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
        <div class="notice ok tall" role="status">
          <Icon path={mdiCheckCircleOutline} size={20} />
          <div>
            <strong>{t.cleanup.organize.finished}</strong>
            {#if history?.[0] && !history[0].undone}<br />{t.cleanup.organize.done(history[0].moved)}{/if}
          </div>
        </div>
      {/if}

      <OrganizeOptionsCard
        bind:layout
        bind:rootIndex
        bind:undatedFolder
        bind:includeVideos
        {roots}
        {folderValid}
        hasPlan={!!plan}
        {planning}
        disabled={applying}
        onpreview={makePlan}
      >
        {#if !plan}{@render blocked()}{/if}
      </OrganizeOptionsCard>

      {#if plan}
        <OrganizePlanCard
          {plan}
          {items}
          {itemsError}
          bind:page={itemsPage}
          pageSize={PAGE_SIZE}
          {busyReason}
          disabled={applying || !!blockError || undoing !== null}
          onapply={apply}
        >
          {@render blocked()}
        </OrganizePlanCard>
      {/if}
    {/if}

    <OrganizeHistory
      {history}
      error={historyError}
      disabled={!!cleanup.runningTool || indexing || applying || undoing !== null}
      onretry={loadHistory}
      onundo={undo}
    />
  </div>
</div>

<style>
  p {
    margin: 0 0 12px;
  }
  .card-stack {
    max-width: 920px;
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
  }
  .notice {
    margin-top: 12px;
  }
  .notice.tall {
    padding: 14px 16px;
    align-items: center;
  }
</style>
