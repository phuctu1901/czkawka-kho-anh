<script lang="ts">
  // The reviewed plan: totals, every move it will make (paged), and the one button that applies it.
  import { mdiAlertOutline, mdiCheckCircleOutline, mdiFolderMoveOutline } from '@mdi/js';
  import type { Snippet } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  import { t } from '../../i18n';
  import type { OrganizeItem, OrganizePlan } from '../../types';
  import { formatBytes } from '../../utils/format';
  import Pager from '../Pager.svelte';
  import PathText from '../PathText.svelte';

  let {
    plan,
    items,
    itemsError,
    page = $bindable(),
    pageSize,
    busyReason,
    disabled,
    onapply,
    children,
  }: {
    plan: OrganizePlan;
    /** The current page of moves; `null` while loading. */
    items: OrganizeItem[] | null;
    itemsError: string | null;
    page: number;
    pageSize: number;
    /** Why applying has to wait (another job is running), if it does. */
    busyReason: string | null;
    disabled: boolean;
    onapply: () => void;
    /** Shown above the apply button, e.g. why the backend refused. */
    children?: Snippet;
  } = $props();

  const count = (n: number) => n.toLocaleString(t.locale);
  const sources = t.info.dateSource as Record<string, string>;
</script>

<section class="card">
  <h2 class="card-title">{t.cleanup.organize.planTitle}</h2>
  <dl class="stats">
    <div class="stat main"><dt>{t.cleanup.organize.toMove}</dt><dd>{count(plan.toMove)}</dd></div>
    <div class="stat"><dt>{t.cleanup.organize.alreadyInPlace}</dt><dd>{count(plan.alreadyInPlace)}</dd></div>
    <div class="stat"><dt>{t.cleanup.organize.undatedCount}</dt><dd>{count(plan.undated)}</dd></div>
    <div class="stat"><dt>{t.cleanup.organize.conflictsRenamed}</dt><dd>{count(plan.conflictsRenamed)}</dd></div>
    <div class="stat"><dt>{t.cleanup.organize.bytes}</dt><dd>{formatBytes(plan.bytes)}</dd></div>
    {#if plan.identicalSkipped > 0}
      <div class="stat"><dt>{t.cleanup.organize.identicalSkipped}</dt><dd>{count(plan.identicalSkipped)}</dd></div>
    {/if}
  </dl>

  {#if plan.toMove === 0}
    <div class="notice ok"><Icon path={mdiCheckCircleOutline} size={18} />{t.cleanup.organize.nothingToMove}</div>
  {:else}
    {#if itemsError}
      <div class="notice danger" role="alert">
        <Icon path={mdiAlertOutline} size={18} />{t.cleanup.organize.itemsError}: {itemsError}
      </div>
    {:else if items === null}
      <div class="center"><div class="spinner" role="status" aria-label={t.common.loading}></div></div>
    {:else}
      <div class="table-wrap">
        <table>
          <thead>
            <tr>
              <th>{t.cleanup.organize.from}</th>
              <th>{t.cleanup.organize.to}</th>
              <th class="src">{t.cleanup.organize.dateSource}</th>
            </tr>
          </thead>
          <tbody>
            {#each items as it (it.id)}
              <tr>
                <td><PathText path={it.from} /></td>
                <td><PathText path={it.to} /></td>
                <td class="src muted">
                  {it.dateSource ? (sources[it.dateSource] ?? it.dateSource) : t.cleanup.organize.noDateSource}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
    <Pager {page} total={plan.toMove} {pageSize} onchange={(p) => (page = p)} />

    {#if busyReason}
      <div class="notice warn"><Icon path={mdiAlertOutline} size={18} />{busyReason}</div>
    {/if}
    {#if children}{@render children()}{/if}
    <div class="actions">
      <button class="btn primary big" disabled={disabled || !!busyReason} onclick={onapply}>
        <Icon path={mdiFolderMoveOutline} size={22} />{t.cleanup.organize.apply(plan.toMove)}
      </button>
      <span class="muted small">{t.cleanup.organize.applyHint}</span>
    </div>
  {/if}
</section>

<style>
  .center {
    display: grid;
    place-items: center;
    min-height: 120px;
  }
  .notice {
    margin-top: 12px;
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
  .stats {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(132px, 1fr));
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
  .stat dd {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
    color: var(--fg);
    font-variant-numeric: tabular-nums;
  }
  .stat.main {
    background: var(--primary-soft);
  }
  .stat.main dd {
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
</style>
