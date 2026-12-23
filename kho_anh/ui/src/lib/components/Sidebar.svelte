<script lang="ts">
  import {
    mdiAccountMultiple,
    mdiAccountMultipleOutline,
    mdiCellphone,
    mdiCellphoneArrowDown,
    mdiCloudLock,
    mdiCloudLockOutline,
    mdiCog,
    mdiCogOutline,
    mdiCompare,
    mdiCompass,
    mdiCompassOutline,
    mdiContentCopy,
    mdiContentDuplicate,
    mdiEyeOutline,
    mdiFolderMove,
    mdiFolderMoveOutline,
    mdiHarddiskRemove,
    mdiHeart,
    mdiHeartOutline,
    mdiImageAlbum,
    mdiImageBroken,
    mdiImageBrokenVariant,
    mdiImageMultiple,
    mdiImageMultipleOutline,
    mdiMap,
    mdiMapOutline,
    mdiTrashCan,
    mdiTrashCanOutline,
  } from '@mdi/js';
  import { t } from '../i18n';
  import { cleanup } from '../stores/cleanup.svelte';
  import { jobs } from '../stores/jobs.svelte';
  import { library } from '../stores/library.svelte';
  import { href, router } from '../stores/router.svelte';
  import type { CleanupTool } from '../types';
  import Icon from './Icon.svelte';
  import Progress from './Progress.svelte';

  interface NavItem {
    /** Route path without the leading slash. */
    id: string;
    label: string;
    icon: string;
    active: string;
    /** Other top-level sections that highlight this entry. */
    also?: string[];
    /** Shows this cleanup tool's result count. */
    badge?: CleanupTool;
  }

  const items: (NavItem | { divider: string })[] = [
    { id: 'photos', label: t.nav.photos, icon: mdiImageMultipleOutline, active: mdiImageMultiple },
    { id: 'explore', label: t.nav.explore, icon: mdiCompassOutline, active: mdiCompass, also: ['search'] },
    { id: 'map', label: t.nav.map, icon: mdiMapOutline, active: mdiMap },
    { id: 'people', label: t.nav.people, icon: mdiAccountMultipleOutline, active: mdiAccountMultiple },
    { divider: t.nav.library },
    { id: 'favorites', label: t.nav.favorites, icon: mdiHeartOutline, active: mdiHeart },
    { id: 'albums', label: t.nav.albums, icon: mdiImageAlbum, active: mdiImageAlbum },
    { id: 'trash', label: t.nav.trash, icon: mdiTrashCanOutline, active: mdiTrashCan },
    { divider: t.nav.cleanup },
    { id: 'cleanup/duplicates', label: t.nav.duplicates, icon: mdiContentCopy, active: mdiContentDuplicate, badge: 'duplicates' },
    { id: 'cleanup/similar', label: t.nav.similar, icon: mdiCompare, active: mdiCompare, badge: 'similar' },
    { id: 'cleanup/broken', label: t.nav.broken, icon: mdiImageBrokenVariant, active: mdiImageBroken, badge: 'broken' },
    { id: 'cleanup/organize', label: t.nav.organize, icon: mdiFolderMoveOutline, active: mdiFolderMove, badge: 'organize' },
    { divider: '' },
    { id: 'iphone', label: t.nav.iphone, icon: mdiCellphone, active: mdiCellphoneArrowDown },
    { id: 'backup', label: t.nav.backup, icon: mdiCloudLockOutline, active: mdiCloudLock },
    { id: 'settings', label: t.nav.settings, icon: mdiCogOutline, active: mdiCog },
  ];

  jobs.init();

  function isActive(item: NavItem): boolean {
    const path = router.segments.join('/');
    return path === item.id || path.startsWith(`${item.id}/`) || (item.also?.includes(router.section) ?? false);
  }

  /** Large counts are shortened so the label keeps its room. */
  function badgeText(n: number): string {
    return n.toLocaleString(t.locale, n >= 10000 ? { notation: 'compact', maximumFractionDigits: 1 } : undefined);
  }

  const status = $derived(library.status);
  const offline = $derived(status?.offlineRoots ?? []);
  const watching = $derived((status?.watching.length ?? 0) > 0);
  const pending = $derived(status?.pendingChanges ?? 0);
</script>

<nav class="sidebar" aria-label={t.nav.label}>
  <div class="items">
    {#each items as item, i (i)}
      {#if 'divider' in item}
        {#if item.divider}
          <div class="divider">{item.divider}</div>
        {:else}
          <div class="spacer"></div>
        {/if}
      {:else}
        {@const on = isActive(item)}
        {@const count = item.badge ? cleanup.counts[item.badge] : null}
        <a class="item" class:active={on} href={href(`/${item.id}`)} aria-current={on ? 'page' : undefined}>
          <Icon path={on ? item.active : item.icon} />
          <span class="label">{item.label}</span>
          {#if count}<span class="count" title={count.toLocaleString(t.locale)}>{badgeText(count)}</span>{/if}
        </a>
      {/if}
    {/each}
  </div>

  <!-- The one place that shows every background job, on every page. -->
  <section class="activity" aria-label={t.jobs.heading}>
    {#if offline.length}
      <a class="offline" href={href('/settings')} title={`${t.shell.offlineLong}\n${offline.join('\n')}`}>
        <Icon path={mdiHarddiskRemove} size={20} />
        <span>
          <strong>{t.shell.offlineTitle}</strong>
          <span class="sub">{t.shell.offlineShort}</span>
        </span>
      </a>
    {/if}
    {#each jobs.list as job (job.id)}
      {@const eta = jobs.etaText(job.id)}
      <a class="job" href={href(job.path)} title={[job.stage, job.detail, eta, job.caution].filter(Boolean).join('\n')}>
        <span class="job-head">
          <span class="job-title">{job.title}</span>
          {#if job.fraction != null}<span class="pct">{Math.floor(job.fraction * 100)}%</span>{/if}
        </span>
        <Progress value={job.fraction} label={job.title} text={job.detail || job.stage} />
        <span class="sub">{job.stage}{eta ? ` · ${eta}` : job.detail ? ` · ${job.detail}` : ''}</span>
        {#if job.caution}<span class="sub caution">{job.caution}</span>{/if}
        <span class="visually-hidden">{t.jobs.open(job.title)}</span>
      </a>
    {:else}
      {#if status && watching}
        <!-- Quiet on purpose: following the folders is the normal state, not a job. -->
        <a class="idle watch" href={href('/settings')} title={t.jobs.watchingHint}>
          <Icon path={mdiEyeOutline} size={16} />
          <span>
            <span class="sub">{t.jobs.watching}</span>
            <span class="sub">{pending > 0 ? t.jobs.pending(pending) : t.settings.assets(status.assetCount)}</span>
          </span>
        </a>
      {:else if status && !offline.length}
        <a class="idle" href={href('/settings')}>{t.settings.assets(status.assetCount)}</a>
      {/if}
    {/each}
  </section>
</nav>

<style>
  .sidebar {
    width: var(--sidebar-w);
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    min-height: 0;
  }
  .items {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: 8px 16px 8px 0;
    overflow-y: auto;
    scrollbar-width: thin;
  }
  /* Rows give up height in short windows before the list has to scroll. */
  .item {
    flex: 0 1 44px;
    min-height: 32px;
    display: flex;
    align-items: center;
    gap: 16px;
    padding-left: 24px;
    border-radius: 0 999px 999px 0;
    font-weight: 500;
    color: var(--fg);
    transition: background 0.12s;
  }
  .item:focus-visible {
    outline-offset: -2px;
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    flex: none;
    margin-right: 12px;
    min-width: 24px;
    height: 22px;
    padding: 0 7px;
    border-radius: 999px;
    display: grid;
    place-items: center;
    background: var(--bg-muted);
    color: var(--fg-muted);
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .item.active .count {
    background: var(--primary);
    color: var(--primary-fg);
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .item.active {
    background: var(--primary-soft);
    color: var(--primary);
  }
  .divider {
    flex: none;
    margin: 14px 0 4px 24px;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--fg-subtle);
  }
  .spacer {
    flex: none;
    height: 1px;
    margin: 10px 0 10px 24px;
    background: var(--border);
  }

  .activity {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 16px 12px;
    border-top: 1px solid var(--border);
    max-height: 46%;
    overflow-y: auto;
    scrollbar-width: thin;
  }
  .activity > a {
    border-radius: 10px;
    padding: 6px 10px;
    flex: none;
  }
  .activity > a:not(.offline):hover {
    background: var(--bg-hover);
  }
  .idle {
    font-size: 12px;
    color: var(--fg-muted);
  }
  .watch {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .watch > span {
    min-width: 0;
  }
  .watch :global(svg) {
    flex: none;
    margin-top: 1px;
  }
  .job {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  .job-head {
    display: flex;
    align-items: baseline;
    gap: 8px;
    font-size: 13px;
    font-weight: 600;
  }
  .job-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pct {
    color: var(--fg-muted);
    font-variant-numeric: tabular-nums;
  }
  .sub {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    line-height: 1.35;
    color: var(--fg-muted);
    font-weight: 400;
    font-variant-numeric: tabular-nums;
  }
  .caution {
    color: var(--warn);
  }
  .offline {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    background: var(--warn-soft);
    color: var(--warn);
    font-size: 13px;
  }
  .offline:hover {
    filter: brightness(0.97);
  }
  .offline > span {
    min-width: 0;
  }
  .offline strong {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .offline .sub {
    color: inherit;
  }
</style>
