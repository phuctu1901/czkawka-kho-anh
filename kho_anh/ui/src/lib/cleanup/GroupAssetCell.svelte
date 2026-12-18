<script lang="ts">
  import { mdiCheckboxBlankOutline, mdiCheckboxMarked, mdiHeart } from '@mdi/js';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import type { GroupAsset } from '../types';
  import { formatShortDate } from '../utils/date';
  import { formatBytes } from '../utils/format';
  import PathText from './PathText.svelte';
  import { similarityPercent } from './similarity';
  import Thumb from './Thumb.svelte';

  let {
    asset,
    ticked,
    suggested,
    showSimilarity = false,
    ontoggle,
    onopen,
  }: {
    asset: GroupAsset & { distance?: number };
    /** Marked for the trash. */
    ticked: boolean;
    /** The backend's suggested keep of its group. */
    suggested: boolean;
    showSimilarity?: boolean;
    ontoggle: () => void;
    onopen: () => void;
  } = $props();
</script>

<div class="cell" class:ticked>
  <div class="media">
    <Thumb
      assetId={asset.id}
      broken={asset.broken}
      offline={asset.offline}
      video={asset.kind === 'video'}
      label={t.cleanup.openViewer}
      {onopen}
    />
    <button
      class="check"
      role="checkbox"
      aria-checked={ticked}
      title={ticked ? t.cleanup.untick : t.cleanup.tick}
      aria-label={ticked ? t.cleanup.untick : t.cleanup.tick}
      onclick={ontoggle}
    >
      <Icon path={ticked ? mdiCheckboxMarked : mdiCheckboxBlankOutline} size={24} />
    </button>
    {#if ticked}
      <span class="pill danger state">{t.cleanup.willTrash}</span>
    {:else}
      <span class="pill ok state" title={suggested ? t.cleanup.keepSuggestedHint : undefined}>
        {suggested ? t.cleanup.keepSuggested : t.cleanup.keep}
      </span>
    {/if}
  </div>
  <PathText path={asset.path} />
  <div class="meta">
    <span>{formatBytes(asset.size)}</span>
    <span>{asset.width > 0 && asset.height > 0 ? `${asset.width} × ${asset.height}` : t.cleanup.noDims}</span>
  </div>
  <div class="meta muted">
    <span>{asset.takenAt ? formatShortDate(asset.takenAt) : t.cleanup.noDate}</span>
    {#if asset.favorite}<span class="fav" title={t.tile.favorite}><Icon path={mdiHeart} size={14} /></span>{/if}
    {#if asset.inAlbums > 0}<span>{t.cleanup.inAlbums(asset.inAlbums)}</span>{/if}
  </div>
  {#if showSimilarity && asset.distance != null && !(suggested && asset.distance === 0)}
    <div class="meta"><span class="pill">{t.cleanup.similarTo(similarityPercent(asset.distance))}</span></div>
  {/if}
</div>

<style>
  .cell {
    width: 200px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px;
    border-radius: 12px;
    border: 2px solid transparent;
    font-size: 13px;
  }
  .cell.ticked {
    border-color: var(--danger);
    background: var(--danger-soft);
  }
  .media {
    position: relative;
    margin-bottom: 2px;
  }
  .check {
    position: absolute;
    left: 6px;
    top: 6px;
    width: 28px;
    height: 28px;
    padding: 0;
    display: grid;
    place-items: center;
    border: 0;
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.92);
    color: #44464f;
    cursor: pointer;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
  }
  .ticked .check {
    color: #c62828;
  }
  .state {
    position: absolute;
    right: 6px;
    top: 9px;
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
  }
  /* Solid backgrounds: the pills sit on top of a photo. */
  .state.ok {
    background: #2e7d32;
    color: #fff;
  }
  .state.danger {
    background: #c62828;
    color: #fff;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px 10px;
    font-variant-numeric: tabular-nums;
  }
  .fav {
    color: var(--danger);
    display: inline-flex;
  }
</style>
