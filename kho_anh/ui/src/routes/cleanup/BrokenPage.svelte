<script lang="ts">
  import {
    mdiAlertOutline,
    mdiArrowRight,
    mdiCheckAll,
    mdiCheckboxBlankOutline,
    mdiCheckboxMarked,
    mdiCheckCircleOutline,
    mdiFolderOpenOutline,
    mdiImageBrokenVariant,
    mdiRefresh,
    mdiShieldCheckOutline,
    mdiTrashCanOutline,
  } from '@mdi/js';
  import { untrack } from 'svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import * as actions from '../../lib/actions';
  import { api, errorMessage } from '../../lib/api';
  import Pager from '../../lib/cleanup/Pager.svelte';
  import PathText from '../../lib/cleanup/PathText.svelte';
  import ScanPanel from '../../lib/cleanup/ScanPanel.svelte';
  import Thumb from '../../lib/cleanup/Thumb.svelte';
  import Icon from '../../lib/components/Icon.svelte';
  import { t } from '../../lib/i18n';
  import { onChange } from '../../lib/stores/changes';
  import { cleanup } from '../../lib/stores/cleanup.svelte';
  import { confirmDialog } from '../../lib/stores/dialogs.svelte';
  import { toasts } from '../../lib/stores/toasts.svelte';
  import { viewer } from '../../lib/stores/viewer.svelte';
  import type { BrokenItem } from '../../lib/types';
  import { formatShortDate } from '../../lib/utils/date';
  import { formatBytes } from '../../lib/utils/format';

  const PAGE_SIZE = 30;

  /** The current page of the current tab. */
  let items = $state<BrokenItem[] | null>(null);
  /** Counts over every broken photo, whatever the tab. */
  let total = $state(0);
  let withGoodCount = $state(0);
  let loading = $state(false);
  let loadError = $state<string | null>(null);
  let reload = $state(0);
  let tab = $state<'with' | 'without'>('with');
  let page = $state(0);
  let busy = $state(false);
  let scroller: HTMLDivElement | undefined = $state();
  /** Broken asset ids marked for the trash. */
  const ticked = new SvelteSet<number>();
  let ownTrash = false;
  let loadToken = 0;

  void cleanup.init();

  const running = $derived(cleanup.runningTool === 'broken');
  const finishedAt = $derived(cleanup.status?.finishedAt?.broken ?? null);
  const withoutGoodCount = $derived(Math.max(0, total - withGoodCount));
  const tabTotal = $derived(tab === 'with' ? withGoodCount : withoutGoodCount);

  $effect(() => {
    void reload;
    void tab;
    void page;
    void cleanup.revision.broken;
    untrack(() => void load());
  });

  $effect(() =>
    onChange((c) => {
      if (ownTrash || (c.type !== 'trashed' && c.type !== 'restored' && c.type !== 'deleted')) return;
      // The list behind the ticks changed; start the selection again.
      ticked.clear();
      reload++;
    }),
  );

  async function load() {
    const token = ++loadToken;
    loading = true;
    try {
      const res = await api.brokenItems(page * PAGE_SIZE, PAGE_SIZE, tab === 'with' ? 'withGoodCopy' : 'withoutGoodCopy');
      if (token !== loadToken) return;
      cleanup.counts.broken = res.total;
      const inTab = tab === 'with' ? res.withGoodCopy : res.total - res.withGoodCopy;
      if (tab === 'with' && res.withGoodCopy === 0 && res.total > 0) {
        // Nothing to show here; the tab effect loads the other one.
        tab = 'without';
        page = 0;
        return;
      }
      const lastPage = Math.max(0, Math.ceil(inTab / PAGE_SIZE) - 1);
      if (page > lastPage) {
        page = lastPage;
        return;
      }
      total = res.total;
      withGoodCount = res.withGoodCopy;
      items = res.items;
      loadError = null;
    } catch (e) {
      if (token === loadToken) loadError = errorMessage(e);
    } finally {
      if (token === loadToken) loading = false;
    }
  }

  /** Broken photos whose good copy was matched by file name, over all pages. */
  async function reliableIds(): Promise<number[]> {
    return api.cleanupSelectExtras('broken');
  }

  function toggle(id: number) {
    if (ticked.has(id)) ticked.delete(id);
    else ticked.add(id);
  }

  async function selectReliable() {
    busy = true;
    try {
      const ids = await reliableIds();
      ticked.clear();
      for (const id of ids) ticked.add(id);
      if (ids.length === 0) toasts.show(t.cleanup.noReliable);
      tab = 'with';
      page = 0;
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busy = false;
    }
  }

  async function trashSelected() {
    const ids = [...ticked];
    let safe: Set<number>;
    try {
      safe = new Set(await reliableIds());
    } catch (e) {
      toasts.error(errorMessage(e));
      return;
    }
    const risky = ids.filter((id) => !safe.has(id)).length;
    const ok = await confirmDialog({
      title: t.cleanup.confirmTrashTitle(ids.length),
      body: (risky > 0 ? t.cleanup.confirmBrokenRisky(risky) : '') + t.cleanup.confirmTrashBody,
      confirmLabel: t.cleanup.confirmTrashButton,
      danger: true,
    });
    if (!ok) return;
    busy = true;
    ownTrash = true;
    try {
      if (await actions.cleanupTrash('broken', ids)) {
        for (const id of ids) ticked.delete(id);
        reload++;
      }
    } finally {
      ownTrash = false;
      busy = false;
    }
  }

  async function openGood(assetId: number) {
    try {
      viewer.open(await api.assetDetail(assetId), null);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  function setTab(next: 'with' | 'without') {
    tab = next;
    page = 0;
  }

  function setPage(p: number) {
    page = p;
    scroller?.scrollTo({ top: 0 });
  }
</script>

<div class="page" bind:this={scroller}>
  <div class="page-header">
    <h1 class="page-title">{t.cleanup.tool.broken}</h1>
    {#if items && total > 0 && !running}
      <span class="muted">{t.cleanup.brokenSummary(total, withGoodCount)}</span>
    {/if}
  </div>
  <p class="muted intro">{t.cleanup.intro.broken}</p>

  <ScanPanel tool="broken" />

  {#if running}
    <!-- Results of the previous scan are being replaced. -->
  {:else if loadError}
    <div class="notice danger block">
      <Icon path={mdiAlertOutline} size={18} />
      <div class="selectable grow"><strong>{t.cleanup.loadError}</strong><br />{loadError}</div>
      <button class="btn" onclick={() => reload++}><Icon path={mdiRefresh} size={18} />{t.common.retry}</button>
    </div>
  {:else if items === null}
    <div class="center"><div class="spinner" role="status" aria-label={t.common.loading}></div></div>
  {:else if total === 0}
    <div class="empty-state">
      {#if finishedAt}
        <span class="ok"><Icon path={mdiCheckCircleOutline} size={56} /></span>
        <h2>{t.cleanup.none.broken}</h2>
        <p>{t.cleanup.noneHint}</p>
      {:else}
        <Icon path={mdiImageBrokenVariant} size={56} />
        <h2>{t.cleanup.neverTitle}</h2>
        <p>{t.cleanup.neverHint}</p>
      {/if}
    </div>
  {:else}
    <div class="toolbar">
      <div class="tabs" role="tablist" aria-label={t.cleanup.brokenTabs}>
        <button role="tab" aria-selected={tab === 'with'} class:on={tab === 'with'} onclick={() => setTab('with')}>
          {t.cleanup.tabWithGood}<span class="count">{withGoodCount.toLocaleString(t.locale)}</span>
        </button>
        <button role="tab" aria-selected={tab === 'without'} class:on={tab === 'without'} onclick={() => setTab('without')}>
          {t.cleanup.tabWithoutGood}<span class="count">{withoutGoodCount.toLocaleString(t.locale)}</span>
        </button>
      </div>
      <span class="grow"></span>
      <button
        class="btn"
        disabled={busy || withGoodCount === 0}
        title={withGoodCount === 0 ? t.cleanup.noReliable : undefined}
        onclick={selectReliable}
      >
        <Icon path={mdiCheckAll} size={20} />{t.cleanup.selectReliable}
      </button>
      {#if ticked.size > 0}
        <button class="btn ghost" disabled={busy} onclick={() => ticked.clear()}>{t.cleanup.clearSelection}</button>
      {/if}
      <button class="btn danger" disabled={busy || ticked.size === 0} onclick={trashSelected}>
        <Icon path={mdiTrashCanOutline} size={20} />{t.cleanup.trashSelected(ticked.size)}
      </button>
    </div>
    <p class="notice ok promise"><Icon path={mdiShieldCheckOutline} size={18} />{t.cleanup.promise}</p>

    {#if tabTotal === 0}
      <p class="muted tab-empty">{tab === 'with' ? t.cleanup.tabEmptyWithGood : t.cleanup.tabEmptyWithoutGood}</p>
    {:else}
      {#if tab === 'without'}
        <div class="notice warn block"><Icon path={mdiAlertOutline} size={18} />{t.cleanup.noGoodCopy}</div>
      {/if}
      <ul class="items" class:loading>
        {#each items as item (item.asset.id)}
          {@const a = item.asset}
          {@const good = item.goodCopy}
          {@const on = ticked.has(a.id)}
          <li class:on>
            <button
              class="check"
              role="checkbox"
              aria-checked={on}
              title={on ? t.cleanup.untick : t.cleanup.tick}
              aria-label={on ? t.cleanup.untick : t.cleanup.tick}
              onclick={() => toggle(a.id)}
            >
              <Icon path={on ? mdiCheckboxMarked : mdiCheckboxBlankOutline} />
            </button>

            <div class="pair">
              <div class="tile">
                <Thumb assetId={a.id} broken label={t.cleanup.brokenLabel} onopen={() => viewer.open(a, null)} />
                <span class="cap danger">{t.cleanup.brokenLabel}</span>
              </div>
              {#if good}
                <span class="arrow"><Icon path={mdiArrowRight} size={20} /></span>
                <div class="tile">
                  <Thumb
                    assetId={good.assetId}
                    label={good.assetId != null ? t.cleanup.openViewer : t.cleanup.goodOutside}
                    onopen={good.assetId != null ? () => openGood(good.assetId!) : undefined}
                  />
                  <span class="cap ok">{t.cleanup.goodLabel}</span>
                </div>
              {/if}
            </div>

            <div class="text">
              <PathText path={a.path} />
              <div class="error selectable">{item.error}</div>
              <div class="muted small">
                {formatBytes(a.size)}{a.takenAt ? ` · ${formatShortDate(a.takenAt)}` : ''}{a.inAlbums > 0
                  ? ` · ${t.cleanup.inAlbums(a.inAlbums)}`
                  : ''}
              </div>
              {#if good}
                <div class="good">
                  <span class="pill {good.reliable ? 'ok' : 'warn'}">{good.reliable ? t.cleanup.reliable : t.cleanup.unreliable}</span>
                  <span class="small">{t.cleanup.goodLabel}: {t.cleanup.matchedBy[good.matchedBy]}</span>
                </div>
                <PathText path={good.path} />
                {#if good.assetId == null}
                  <div class="muted small">{t.cleanup.goodOutside}</div>
                {/if}
              {/if}
            </div>

            <button class="btn ghost reveal" onclick={() => actions.revealInFinder(a.id)}>
              <Icon path={mdiFolderOpenOutline} size={18} />{t.cleanup.reveal}
            </button>
          </li>
        {/each}
      </ul>
      <Pager {page} total={tabTotal} pageSize={PAGE_SIZE} disabled={loading} onchange={setPage} />
    {/if}
  {/if}
</div>

<style>
  .intro {
    margin: -4px 0 16px;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .ok {
    color: var(--ok);
  }
  .center {
    display: grid;
    place-items: center;
    min-height: 240px;
  }
  .notice.block {
    margin: 0 0 12px;
    max-width: 760px;
    align-items: center;
  }
  .notice.danger.block {
    margin-top: 16px;
  }
  .toolbar {
    position: sticky;
    top: -24px;
    z-index: 2;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 20px;
    padding: 10px 0;
    background: var(--bg);
    border-bottom: 1px solid var(--border);
  }
  /* When the row wraps in a narrow window the destructive action keeps its place on the right. */
  .toolbar .danger {
    margin-left: auto;
  }
  .tabs {
    display: inline-flex;
    padding: 3px;
    border-radius: 999px;
    background: var(--bg-muted);
  }
  .tabs button {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 14px;
    border: 0;
    border-radius: 999px;
    background: transparent;
    cursor: pointer;
    font-weight: 500;
    color: var(--fg-muted);
  }
  .tabs button.on {
    background: var(--bg-elevated);
    color: var(--primary);
    font-weight: 600;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.18);
  }
  .count {
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    opacity: 0.8;
  }
  .promise {
    margin: 10px 0 16px;
  }
  .tab-empty {
    padding: 48px 0;
    text-align: center;
  }
  .items {
    list-style: none;
    margin: 0 0 16px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 12px;
  }
  .items.loading {
    opacity: 0.6;
  }
  .items li {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 12px 12px 12px 8px;
  }
  .items li + li {
    border-top: 1px solid var(--border);
  }
  .items li.on {
    background: var(--danger-soft);
  }
  .check {
    width: 40px;
    height: 40px;
    flex: none;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 999px;
    background: transparent;
    color: var(--fg-muted);
    cursor: pointer;
  }
  .check:hover {
    background: var(--bg-hover);
  }
  .on .check {
    color: var(--danger);
  }
  .pair {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
    width: 226px;
  }
  .tile {
    position: relative;
    width: 100px;
    flex: none;
  }
  .arrow {
    color: var(--fg-subtle);
  }
  .cap {
    position: absolute;
    left: 4px;
    bottom: 4px;
    padding: 1px 6px;
    border-radius: 6px;
    font-size: 11px;
    font-weight: 600;
    color: #fff;
    pointer-events: none;
  }
  .cap.danger {
    background: #c62828;
  }
  .cap.ok {
    background: #2e7d32;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .error {
    color: var(--danger);
    font-size: 13px;
  }
  .good {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 6px;
  }
  .reveal {
    flex: none;
    height: 34px;
    padding: 0 12px;
  }
</style>
