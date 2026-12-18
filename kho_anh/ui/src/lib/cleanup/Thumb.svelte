<script lang="ts">
  import { mdiAlertCircleOutline, mdiCloudOffOutline, mdiImageBrokenVariant, mdiPlay } from '@mdi/js';
  import { mediaUrl } from '../api';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';

  /** Square thumbnail button. `assetId: null` or `broken` renders a placeholder instead of an image. */
  let {
    assetId,
    broken = false,
    offline = false,
    video = false,
    label,
    onopen,
  }: {
    assetId: number | null;
    broken?: boolean;
    offline?: boolean;
    video?: boolean;
    label: string;
    onopen?: () => void;
  } = $props();

  let failed = $state(false);
</script>

<button class="thumb" title={label} aria-label={label} disabled={!onopen} onclick={onopen}>
  {#if assetId != null && !broken && !failed}
    <img src={mediaUrl('thumb', assetId)} alt="" loading="lazy" decoding="async" draggable="false" onerror={() => (failed = true)} />
  {:else}
    <span class="placeholder"><Icon path={broken ? mdiImageBrokenVariant : mdiAlertCircleOutline} size={32} /></span>
  {/if}
  {#if video}
    <span class="badge top"><Icon path={mdiPlay} size={18} /></span>
  {/if}
  {#if offline}
    <span class="badge warn" title={t.tile.offline}><Icon path={mdiCloudOffOutline} size={18} /></span>
  {/if}
</button>

<style>
  .thumb {
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 1;
    padding: 0;
    border: 0;
    border-radius: 8px;
    overflow: hidden;
    background: var(--tile-bg);
    cursor: pointer;
  }
  .thumb:disabled {
    cursor: default;
  }
  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .placeholder {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--fg-subtle);
  }
  .badge {
    position: absolute;
    left: 6px;
    bottom: 6px;
    color: #fff;
    filter: drop-shadow(0 1px 2px rgba(0, 0, 0, 0.5));
  }
  .badge.top {
    left: auto;
    bottom: auto;
    right: 6px;
    top: 6px;
  }
  .badge.warn {
    color: #ffcc80;
  }
</style>
