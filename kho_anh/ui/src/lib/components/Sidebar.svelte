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
    mdiCompass,
    mdiCompassOutline,
    mdiHeart,
    mdiHeartOutline,
    mdiImageAlbum,
    mdiImageMultiple,
    mdiImageMultipleOutline,
    mdiMap,
    mdiMapOutline,
    mdiTrashCan,
    mdiTrashCanOutline,
  } from '@mdi/js';
  import { t } from '../i18n';
  import { library } from '../stores/library.svelte';
  import { href, router } from '../stores/router.svelte';
  import Icon from './Icon.svelte';

  const items = [
    { id: 'photos', label: t.nav.photos, icon: mdiImageMultipleOutline, active: mdiImageMultiple },
    { id: 'explore', label: t.nav.explore, icon: mdiCompassOutline, active: mdiCompass, also: ['search'] },
    { id: 'map', label: t.nav.map, icon: mdiMapOutline, active: mdiMap },
    { id: 'people', label: t.nav.people, icon: mdiAccountMultipleOutline, active: mdiAccountMultiple },
    { divider: t.nav.library },
    { id: 'favorites', label: t.nav.favorites, icon: mdiHeartOutline, active: mdiHeart },
    { id: 'albums', label: t.nav.albums, icon: mdiImageAlbum, active: mdiImageAlbum },
    { id: 'trash', label: t.nav.trash, icon: mdiTrashCanOutline, active: mdiTrashCan },
    { divider: '' },
    { id: 'iphone', label: t.nav.iphone, icon: mdiCellphone, active: mdiCellphoneArrowDown },
    { id: 'backup', label: t.nav.backup, icon: mdiCloudLockOutline, active: mdiCloudLock },
    { id: 'settings', label: t.nav.settings, icon: mdiCogOutline, active: mdiCog },
  ] as const;

  const status = $derived(library.status);
  const pct = $derived(
    status && status.running && status.total > 0 ? Math.round((status.done / status.total) * 100) : null,
  );
</script>

<nav class="sidebar">
  {#each items as item, i (i)}
    {#if 'divider' in item}
      {#if item.divider}
        <div class="divider">{item.divider}</div>
      {:else}
        <div class="spacer"></div>
      {/if}
    {:else}
      {@const isActive =
        router.section === item.id || ('also' in item && (item.also as readonly string[]).includes(router.section))}
      <a class="item" class:active={isActive} href={href(`/${item.id}`)} aria-current={isActive ? 'page' : undefined}>
        <Icon path={isActive ? item.active : item.icon} />
        <span>{item.label}</span>
      </a>
    {/if}
  {/each}

  {#if status}
    <a class="status" href={href('/settings')}>
      {#if status.running}
        <div class="status-line">{t.settings.stage[status.stage]}…</div>
        <div class="progress"><div style="width: {pct ?? 0}%"></div></div>
        {#if status.total > 0}
          <div class="status-sub">
            {status.done.toLocaleString(t.locale)} / {status.total.toLocaleString(t.locale)}
          </div>
        {/if}
      {:else}
        <div class="status-sub">{t.settings.assets(status.assetCount)}</div>
      {/if}
    </a>
  {/if}
</nav>

<style>
  .sidebar {
    width: var(--sidebar-w);
    flex: none;
    display: flex;
    flex-direction: column;
    padding: 8px 16px 16px 0;
    overflow-y: auto;
    background: var(--bg);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 16px;
    height: 48px;
    padding-left: 24px;
    border-radius: 0 999px 999px 0;
    font-weight: 500;
    color: var(--fg);
    transition: background 0.12s;
  }
  .item:hover {
    background: var(--bg-hover);
  }
  .item.active {
    background: var(--primary-soft);
    color: var(--primary);
  }
  .divider {
    margin: 16px 0 6px 24px;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--fg-subtle);
  }
  .spacer {
    height: 1px;
    margin: 12px 0 12px 24px;
    background: var(--border);
  }
  .status {
    margin: auto 0 0 16px;
    padding: 12px;
    border-radius: 12px;
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .status-line {
    font-size: 13px;
    font-weight: 600;
  }
  .status-sub {
    font-size: 12px;
    color: var(--fg-muted);
  }
</style>
