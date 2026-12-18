<script lang="ts">
  import {
    mdiAlertOutline,
    mdiCheckAll,
    mdiCheckCircleOutline,
    mdiCompare,
    mdiContentCopy,
    mdiEyeOffOutline,
    mdiImageMultipleOutline,
    mdiRefresh,
    mdiShieldCheckOutline,
    mdiTrashCanOutline,
  } from '@mdi/js';
  import { untrack } from 'svelte';
  import { SvelteMap, SvelteSet } from 'svelte/reactivity';
  import * as actions from '../../lib/actions';
  import { api, errorMessage } from '../../lib/api';
  import CompareView from '../../lib/cleanup/CompareView.svelte';
  import GroupAssetCell from '../../lib/cleanup/GroupAssetCell.svelte';
  import Pager from '../../lib/cleanup/Pager.svelte';
  import ScanPanel from '../../lib/cleanup/ScanPanel.svelte';
  import Icon from '../../lib/components/Icon.svelte';
  import { t } from '../../lib/i18n';
  import { onChange } from '../../lib/stores/changes';
  import { cleanup } from '../../lib/stores/cleanup.svelte';
  import { confirmDialog } from '../../lib/stores/dialogs.svelte';
  import { toasts } from '../../lib/stores/toasts.svelte';
  import { listNav, viewer } from '../../lib/stores/viewer.svelte';
  import type { GroupAsset, GroupTool, Similarity } from '../../lib/types';
  import { formatBytes } from '../../lib/utils/format';

  /** Exact duplicates and similar images share this page; the page is re-created when `tool` changes. */
  let { tool }: { tool: GroupTool } = $props();

  type Asset = GroupAsset & { distance?: number };
  /** Common shape of `DuplicateGroup` and `SimilarGroup`. */
  interface Group {
    id: number;
    assets: Asset[];
    suggestedKeepId: number;
    size?: number;
    wastedBytes?: number;
  }

  const PAGE_SIZE = 20;
  const SIMILARITIES: Similarity[] = ['strict', 'normal', 'loose'];

  let page = $state(0);
  let groups = $state<Group[] | null>(null);
  let total = $state(0);
  let wastedBytes = $state(0);
  let loadError = $state<string | null>(null);
  let loading = $state(false);
  let reload = $state(0);
  let busy = $state(false);
  let similarity = $state<Similarity>('normal');
  let comparingId = $state<number | null>(null);
  /** Group that just refused a tick because it would leave no copy. */
  let blockedId = $state<number | null>(null);
  let scroller: HTMLDivElement | undefined = $state();

  /** Asset ids marked for the trash, across all pages. */
  const ticked = new SvelteSet<number>();
  /** Groups skipped for this visit → their asset ids. */
  const skipped = new SvelteMap<number, number[]>();
  /** Groups whose extras were already pre-ticked, so paging back keeps the user's changes. */
  const preTicked = new Set<number>();
  let preTick = true;
  let ownTrash = false;
  let loadToken = 0;

  void cleanup.init();

  const running = $derived(cleanup.runningTool === tool);
  const finishedAt = $derived(cleanup.status?.finishedAt?.[tool] ?? null);
  const visible = $derived((groups ?? []).filter((g) => !skipped.has(g.id)));
  const comparing = $derived(comparingId == null ? null : (visible.find((g) => g.id === comparingId) ?? null));

  $effect(() => {
    void page;
    void reload;
    void cleanup.revision[tool];
    untrack(() => void load());
  });

  // A new scan replaces every group.
  $effect(() => {
    void cleanup.revision[tool];
    untrack(resetSelection);
  });

  // Trashing or restoring elsewhere (e.g. in the viewer) changes the groups behind the selection.
  $effect(() =>
    onChange((c) => {
      if (ownTrash || (c.type !== 'trashed' && c.type !== 'restored' && c.type !== 'deleted')) return;
      if (ticked.size > 0) toasts.show(t.cleanup.selectionReset);
      resetSelection();
      reload++;
    }),
  );

  function resetSelection() {
    ticked.clear();
    preTicked.clear();
    preTick = true;
    blockedId = null;
  }

  function keepOf(g: Group): Asset {
    return g.assets.find((a) => a.id === g.suggestedKeepId) ?? g.assets[0];
  }

  /** Pre-ticks the extras of newly seen groups and guarantees no group is ticked completely. */
  function applyDefaults(list: Group[]) {
    for (const g of list) {
      if (skipped.has(g.id) || g.assets.length === 0) continue;
      const keep = keepOf(g);
      if (preTick && !preTicked.has(g.id)) {
        preTicked.add(g.id);
        for (const a of g.assets) if (a.id !== keep.id) ticked.add(a.id);
      }
      if (g.assets.every((a) => ticked.has(a.id))) ticked.delete(keep.id);
    }
  }

  async function load() {
    const token = ++loadToken;
    loading = true;
    try {
      const offset = page * PAGE_SIZE;
      const res =
        tool === 'duplicates' ? await api.duplicateGroups(offset, PAGE_SIZE) : await api.similarGroups(offset, PAGE_SIZE);
      if (token !== loadToken) return;
      cleanup.counts[tool] = res.total;
      const lastPage = Math.max(0, Math.ceil(res.total / PAGE_SIZE) - 1);
      if (page > lastPage) {
        // Trashing emptied the last page; the page effect loads the new last one.
        page = lastPage;
        return;
      }
      applyDefaults(res.groups);
      total = res.total;
      wastedBytes = 'wastedBytes' in res ? res.wastedBytes : 0;
      groups = res.groups;
      loadError = null;
    } catch (e) {
      if (token === loadToken) loadError = errorMessage(e);
    } finally {
      if (token === loadToken) loading = false;
    }
  }

  function groupMeta(g: Group): string {
    const parts = [t.cleanup.groupFiles(g.assets.length)];
    if (g.size != null) parts.push(t.cleanup.groupEach(formatBytes(g.size)));
    if (g.wastedBytes != null) parts.push(t.cleanup.groupWasted(formatBytes(g.wastedBytes)));
    return parts.join(' · ');
  }

  function tickedIn(g: Group): number[] {
    return g.assets.filter((a) => ticked.has(a.id)).map((a) => a.id);
  }

  /** Returns false when ticking was refused because it would leave no copy of the group. */
  function toggle(g: Group, a: Asset): boolean {
    if (ticked.has(a.id)) {
      ticked.delete(a.id);
      blockedId = null;
      return true;
    }
    if (g.assets.every((x) => x.id === a.id || ticked.has(x.id))) {
      blockedId = g.id;
      return false;
    }
    ticked.add(a.id);
    blockedId = null;
    return true;
  }

  function skip(g: Group) {
    const ids = g.assets.map((a) => a.id);
    for (const id of ids) ticked.delete(id);
    skipped.set(g.id, ids);
    if (blockedId === g.id) blockedId = null;
  }

  function showSkipped() {
    // They come back unticked; the user decides again.
    skipped.clear();
  }

  async function selectExtras() {
    busy = true;
    try {
      const ids = await api.cleanupSelectExtras(tool);
      const excluded = new Set([...skipped.values()].flat());
      ticked.clear();
      for (const id of ids) if (!excluded.has(id)) ticked.add(id);
      preTick = true;
      blockedId = null;
      if (groups) applyDefaults(groups);
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busy = false;
    }
  }

  function clearSelection() {
    ticked.clear();
    preTick = false;
    blockedId = null;
  }

  async function trash(ids: number[]) {
    if (!ids.length) return;
    busy = true;
    ownTrash = true;
    try {
      if (await actions.trash(ids)) {
        for (const id of ids) ticked.delete(id);
        reload++;
      }
    } finally {
      ownTrash = false;
      busy = false;
    }
  }

  async function trashSelected() {
    // Every loaded group keeps at least one copy; never send a selection that breaks this.
    if (visible.some((g) => g.assets.length > 0 && g.assets.every((a) => ticked.has(a.id)))) {
      toasts.error(t.cleanup.keepOne);
      return;
    }
    const ids = [...ticked];
    const ok = await confirmDialog({
      title: t.cleanup.confirmTrashTitle(ids.length),
      body: t.cleanup.confirmTrashBody,
      confirmLabel: t.cleanup.confirmTrashButton,
      danger: true,
    });
    if (ok) await trash(ids);
  }

  function open(g: Group, a: Asset) {
    viewer.open(a, listNav(() => g.assets));
  }

  function setPage(p: number) {
    page = p;
    blockedId = null;
    scroller?.scrollTo({ top: 0 });
  }
</script>

<div class="page" bind:this={scroller}>
  <div class="page-header">
    <h1 class="page-title">{t.cleanup.tool[tool]}</h1>
    {#if groups && total > 0 && !running}
      <span class="muted">
        {tool === 'duplicates' ? t.cleanup.summaryDuplicates(total, formatBytes(wastedBytes)) : t.cleanup.summarySimilar(total)}
      </span>
    {/if}
  </div>
  <p class="muted intro">{t.cleanup.intro[tool]}</p>

  <ScanPanel {tool} similarity={tool === 'similar' ? similarity : undefined}>
    {#snippet options()}
      {#if tool === 'similar'}
        <div class="segmented" role="radiogroup" aria-label={t.cleanup.similarity.label}>
          {#each SIMILARITIES as s (s)}
            <button
              role="radio"
              aria-checked={similarity === s}
              class:on={similarity === s}
              title={t.cleanup.similarityHint[s]}
              onclick={() => (similarity = s)}
            >
              {t.cleanup.similarity[s]}
            </button>
          {/each}
        </div>
      {/if}
    {/snippet}
  </ScanPanel>
  {#if tool === 'similar' && !running}
    <p class="muted small level-hint">{t.cleanup.similarity.label}: {t.cleanup.similarityHint[similarity]}</p>
  {/if}

  {#if running}
    <!-- Results of the previous scan are being replaced. -->
  {:else if loadError}
    <div class="notice danger block">
      <Icon path={mdiAlertOutline} size={18} />
      <div class="selectable grow"><strong>{t.cleanup.loadError}</strong><br />{loadError}</div>
      <button class="btn" onclick={() => reload++}><Icon path={mdiRefresh} size={18} />{t.common.retry}</button>
    </div>
  {:else if groups === null}
    <div class="center"><div class="spinner"></div></div>
  {:else if total === 0}
    <div class="empty-state">
      {#if finishedAt}
        <span class="ok"><Icon path={mdiCheckCircleOutline} size={56} /></span>
        <h2>{t.cleanup.none[tool]}</h2>
        <p>{t.cleanup.noneHint}</p>
      {:else}
        <Icon path={tool === 'duplicates' ? mdiContentCopy : mdiImageMultipleOutline} size={56} />
        <h2>{t.cleanup.neverTitle}</h2>
        <p>{t.cleanup.neverHint}</p>
      {/if}
    </div>
  {:else}
    <div class="toolbar">
      <button class="btn" disabled={busy} onclick={selectExtras}>
        <Icon path={mdiCheckAll} size={20} />{t.cleanup.selectExtras}
      </button>
      <button class="btn ghost" disabled={busy || ticked.size === 0} onclick={clearSelection}>
        {t.cleanup.clearSelection}
      </button>
      <span class="grow"></span>
      <button class="btn danger" disabled={busy || ticked.size === 0} onclick={trashSelected}>
        <Icon path={mdiTrashCanOutline} size={20} />{t.cleanup.trashSelected(ticked.size)}
      </button>
    </div>
    <p class="promise"><Icon path={mdiShieldCheckOutline} size={18} />{t.cleanup.promise}</p>

    <div class="groups" class:loading>
      {#each visible as g, i (g.id)}
        {@const selected = tickedIn(g)}
        <section class="card group">
          <div class="group-head">
            <h2>{t.cleanup.groupTitle(page * PAGE_SIZE + (groups?.indexOf(g) ?? i) + 1)}</h2>
            <span class="muted small">{groupMeta(g)}</span>
            <span class="grow"></span>
            {#if tool === 'similar'}
              <button class="btn ghost" onclick={() => (comparingId = g.id)}>
                <Icon path={mdiCompare} size={18} />{t.cleanup.compare}
              </button>
            {/if}
            <button class="btn ghost" disabled={busy} onclick={() => skip(g)}>
              <Icon path={mdiEyeOffOutline} size={18} />{t.cleanup.skipGroup}
            </button>
            <button class="btn" disabled={busy || selected.length === 0} onclick={() => trash(selected)}>
              <Icon path={mdiTrashCanOutline} size={18} />{t.cleanup.trashGroup(selected.length)}
            </button>
          </div>
          {#if blockedId === g.id}
            <div class="notice warn" role="alert">
              <Icon path={mdiAlertOutline} size={18} />
              <div><strong>{t.cleanup.keepOneTitle}</strong><br />{t.cleanup.keepOne}</div>
            </div>
          {/if}
          <div class="assets">
            {#each g.assets as a (a.id)}
              <GroupAssetCell
                asset={a}
                ticked={ticked.has(a.id)}
                suggested={a.id === g.suggestedKeepId}
                showSimilarity={tool === 'similar'}
                ontoggle={() => toggle(g, a)}
                onopen={() => open(g, a)}
              />
            {/each}
          </div>
        </section>
      {/each}
    </div>

    {#if skipped.size > 0}
      <p class="muted small skipped">
        {t.cleanup.skipped(skipped.size)}
        <button class="link" onclick={showSkipped}>{t.cleanup.showSkipped}</button>
      </p>
    {/if}
    <Pager {page} {total} pageSize={PAGE_SIZE} disabled={loading} onchange={setPage} />
  {/if}
</div>

{#if comparing}
  <CompareView
    assets={comparing.assets}
    suggestedKeepId={comparing.suggestedKeepId}
    isTicked={(id) => ticked.has(id)}
    ontoggle={(a) => {
      if (comparing && !toggle(comparing, a)) toasts.show(t.cleanup.keepOne, 'info', 6000);
    }}
    onclose={() => (comparingId = null)}
  />
{/if}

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
  .level-hint {
    margin: 8px 0 0;
  }
  .notice.block {
    margin-top: 16px;
    max-width: 760px;
    align-items: center;
  }
  .segmented {
    display: inline-flex;
    padding: 3px;
    border-radius: 999px;
    background: var(--bg-muted);
  }
  .segmented button {
    height: 32px;
    padding: 0 16px;
    border: 0;
    border-radius: 999px;
    background: transparent;
    cursor: pointer;
    font-weight: 500;
    color: var(--fg-muted);
  }
  .segmented button.on {
    background: var(--bg-elevated);
    color: var(--primary);
    font-weight: 600;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.18);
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
  .promise {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    margin: 10px 0 16px;
    font-size: 13px;
    color: var(--fg-muted);
  }
  .groups {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-bottom: 16px;
  }
  .groups.loading {
    opacity: 0.6;
  }
  .group {
    padding: 12px 14px 10px;
  }
  .group-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px 12px;
    padding-left: 6px;
  }
  .group-head h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .group-head .btn {
    height: 34px;
    padding: 0 14px;
  }
  .group .notice {
    margin: 8px 6px 0;
  }
  .assets {
    display: flex;
    gap: 6px;
    margin-top: 8px;
    flex-wrap: wrap;
  }
  .skipped {
    text-align: center;
    margin: 0 0 12px;
  }
  .link {
    border: 0;
    padding: 0;
    background: none;
    color: var(--primary);
    font-weight: 600;
    cursor: pointer;
  }
</style>
