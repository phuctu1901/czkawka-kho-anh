<script lang="ts">
  import {
    mdiClose,
    mdiDeleteForeverOutline,
    mdiDeleteOutline,
    mdiHeart,
    mdiHeartOutline,
    mdiHistory,
    mdiImageMinusOutline,
    mdiPlus,
  } from '@mdi/js';
  import * as actions from '../actions';
  import { t } from '../i18n';
  import { selection } from '../stores/selection.svelte';
  import Icon from './Icon.svelte';

  const ctx = $derived(selection.context);
  const allFavorite = $derived([...selection.assets.values()].every((a) => a.favorite));
  let busy = $state(false);

  async function act(fn: () => Promise<unknown>) {
    if (busy) return;
    busy = true;
    try {
      await fn();
    } finally {
      busy = false;
    }
  }
</script>

<div class="bar" role="toolbar" aria-label={t.selection.label}>
  <button class="icon-btn" aria-label={t.selection.clear} title={t.selection.clear} onclick={() => selection.clear()}>
    <Icon path={mdiClose} />
  </button>
  <span class="count" role="status">{t.selection.count(selection.size)}</span>
  <div class="actions">
    {#if ctx.kind === 'trash'}
      <button class="btn ghost" disabled={busy} onclick={() => act(() => actions.restore(selection.ids))}>
        <Icon path={mdiHistory} size={20} />{t.selection.restore}
      </button>
      <button
        class="btn ghost danger-text"
        disabled={busy}
        onclick={() => act(() => actions.emptyTrash(selection.ids, selection.size))}
      >
        <Icon path={mdiDeleteForeverOutline} size={20} />{t.selection.deleteForever}
      </button>
    {:else}
      <button
        class="btn ghost"
        disabled={busy}
        onclick={() => act(() => actions.setFavorite(selection.ids, !allFavorite))}
      >
        <Icon path={allFavorite ? mdiHeart : mdiHeartOutline} size={20} />
        {allFavorite ? t.selection.unfavorite : t.selection.favorite}
      </button>
      <button class="btn ghost" disabled={busy} onclick={() => act(() => actions.addToAlbum(selection.ids))}>
        <Icon path={mdiPlus} size={20} />{t.selection.addToAlbum}
      </button>
      {#if ctx.kind === 'album'}
        {@const albumId = ctx.albumId}
        <button
          class="btn ghost"
          disabled={busy}
          onclick={() => act(() => actions.removeFromAlbum(albumId, selection.ids))}
        >
          <Icon path={mdiImageMinusOutline} size={20} />{t.selection.removeFromAlbum}
        </button>
      {/if}
      <button class="btn ghost" disabled={busy} onclick={() => act(() => actions.trash(selection.ids))}>
        <Icon path={mdiDeleteOutline} size={20} />{t.selection.trash}
      </button>
    {/if}
  </div>
</div>

<style>
  .bar {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 16px;
    margin-right: -16px;
    height: 100%;
    background: var(--primary-soft);
  }
  .count {
    font-size: 16px;
    font-weight: 600;
    color: var(--primary);
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .actions {
    margin-left: auto;
    display: flex;
    gap: 4px;
  }
</style>
