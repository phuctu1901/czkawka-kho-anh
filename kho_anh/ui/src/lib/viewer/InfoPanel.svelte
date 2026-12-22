<script lang="ts">
  import {
    mdiCalendar,
    mdiCameraIris,
    mdiCameraOutline,
    mdiClose,
    mdiCloudAlertOutline,
    mdiCloudCheckOutline,
    mdiCloudClockOutline,
    mdiCloudOffOutline,
    mdiDeleteClockOutline,
    mdiImageAlbum,
    mdiImageOutline,
    mdiMapMarkerOutline,
  } from '@mdi/js';
  import { mediaUrl } from '../api';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import MiniMap from '../map/MiniMap.svelte';
  import { href } from '../stores/router.svelte';
  import type { AssetDetail } from '../types';
  import { formatDateTime, formatShortDateTime } from '../utils/date';
  import { formatBytes, formatExposure, formatNumber } from '../utils/format';

  let {
    detail,
    onclose,
    onnavigate,
  }: { detail: AssetDetail | null; onclose: () => void; onnavigate: () => void } = $props();

  const backupBadge = {
    none: { icon: mdiCloudOffOutline, tone: '' },
    pending: { icon: mdiCloudClockOutline, tone: 'warn' },
    uploaded: { icon: mdiCloudCheckOutline, tone: 'ok' },
    failed: { icon: mdiCloudAlertOutline, tone: 'danger' },
  } as const;

  const when = $derived(detail ? formatDateTime(detail.takenAt) : null);
  const camera = $derived(detail ? [detail.make, detail.model].filter(Boolean).join(' ') : '');
  const exposure = $derived.by(() => {
    if (!detail) return '';
    const parts: string[] = [];
    if (detail.fNumber) parts.push(`ƒ/${formatNumber(detail.fNumber)}`);
    if (detail.exposureTime) parts.push(formatExposure(detail.exposureTime));
    if (detail.focalLength) parts.push(`${formatNumber(detail.focalLength)} mm`);
    if (detail.iso) parts.push(`ISO ${detail.iso}`);
    return parts.join(' · ');
  });
  const dims = $derived.by(() => {
    if (!detail) return '';
    const parts: string[] = [];
    if (detail.width && detail.height) {
      parts.push(`${detail.width} × ${detail.height}`);
      if (detail.kind === 'image') parts.push(t.info.megapixels(formatNumber((detail.width * detail.height) / 1e6)));
    }
    parts.push(formatBytes(detail.size));
    return parts.join(' · ');
  });
</script>

<aside class="info" aria-label={t.info.title}>
  <header>
    <button class="icon-btn" aria-label={t.info.close} title={`${t.info.close} (I)`} onclick={onclose}>
      <Icon path={mdiClose} />
    </button>
    <h2>{t.info.title}</h2>
  </header>

  {#if !detail}
    <div class="center"><div class="spinner" role="status" aria-label={t.common.loading}></div></div>
  {:else}
    {#if detail.people.length}
      <section>
        <h3>{t.info.people}</h3>
        <div class="people">
          {#each detail.people as p (p.faceId)}
            <a class="person" href={href(`/people/${p.id}`)} onclick={onnavigate}>
              <img src={mediaUrl('face', p.faceId)} alt="" loading="lazy" decoding="async" />
              <span class:unnamed={!p.name}>{p.name || t.people.unnamed}</span>
            </a>
          {/each}
        </div>
      </section>
    {/if}

    <section>
      <h3>{t.info.details}</h3>
      <div class="row">
        <Icon path={mdiCalendar} />
        <div>
          {#if when}
            <div class="primary">{when.date}</div>
            <div class="secondary">
              {when.time}{detail.dateSource ? ` · ${t.info.dateSource[detail.dateSource]}` : ''}
            </div>
          {:else}
            <div class="primary">{t.info.noDate}</div>
          {/if}
        </div>
      </div>

      <div class="row">
        <Icon path={mdiImageOutline} />
        <div class="min0">
          <div class="primary break selectable">{detail.fileName}</div>
          <div class="secondary">{dims}</div>
          <div class="secondary path selectable" title={detail.path}>{detail.path}</div>
          {#if detail.backupState}
            {@const badge = backupBadge[detail.backupState]}
            <span class="pill backup {badge.tone}">
              <Icon path={badge.icon} size={14} />{t.info.backupState[detail.backupState]}
            </span>
          {/if}
        </div>
      </div>

      {#if camera || exposure}
        <div class="row">
          <Icon path={mdiCameraOutline} />
          <div>
            {#if camera}<div class="primary">{camera}</div>{/if}
            {#if exposure}<div class="secondary">{exposure}</div>{/if}
          </div>
        </div>
      {/if}

      {#if detail.lens}
        <div class="row">
          <Icon path={mdiCameraIris} />
          <div class="primary">{detail.lens}</div>
        </div>
      {/if}

      {#if detail.trashedAt}
        <div class="row">
          <Icon path={mdiDeleteClockOutline} />
          <div class="secondary">{t.info.trashedAt(formatShortDateTime(detail.trashedAt))}</div>
        </div>
      {/if}
    </section>

    {#if detail.albums.length}
      <section>
        <h3>{t.info.albums}</h3>
        {#each detail.albums as album (album.id)}
          <a class="row link" href={href(`/albums/${album.id}`)} onclick={onnavigate}>
            <Icon path={mdiImageAlbum} />
            <span class="primary">{album.name || t.albums.untitled}</span>
          </a>
        {/each}
      </section>
    {/if}

    {#if detail.latitude != null && detail.longitude != null}
      <section>
        <h3>{t.info.location}</h3>
        {#key detail.id}
          <MiniMap lat={detail.latitude} lon={detail.longitude} />
        {/key}
        <div class="row coords">
          <Icon path={mdiMapMarkerOutline} size={18} />
          <span class="secondary selectable">
            {detail.latitude.toFixed(5)}, {detail.longitude.toFixed(5)}
          </span>
        </div>
      </section>
    {/if}
  {/if}
</aside>

<style>
  .info {
    width: 360px;
    flex: none;
    height: 100%;
    overflow-y: auto;
    background: var(--bg);
    color: var(--fg);
    border-left: 1px solid var(--border);
    padding: 8px 20px 32px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 56px;
    margin-left: -8px;
  }
  h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }
  section {
    margin-top: 16px;
  }
  h3 {
    margin: 0 0 12px;
    font-size: 12px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--fg-subtle);
  }
  .row {
    display: flex;
    gap: 16px;
    align-items: flex-start;
    margin-bottom: 16px;
    color: var(--fg-muted);
  }
  .row.link {
    align-items: center;
    margin-bottom: 8px;
  }
  .row.link:hover .primary {
    color: var(--primary);
  }
  .row.coords {
    margin-top: 8px;
    align-items: center;
    gap: 8px;
  }
  .primary {
    color: var(--fg);
    font-weight: 500;
  }
  .secondary {
    font-size: 13px;
    color: var(--fg-muted);
  }
  .min0 {
    min-width: 0;
  }
  .break {
    word-break: break-all;
  }
  .path {
    word-break: break-all;
    font-size: 12px;
    line-height: 1.45;
    margin-top: 2px;
  }
  .backup {
    margin-top: 8px;
  }
  .people {
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }
  .person {
    width: 72px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    font-size: 12px;
    text-align: center;
  }
  .person img {
    width: 64px;
    height: 64px;
    border-radius: 50%;
    object-fit: cover;
    background: var(--tile-bg);
  }
  .person:hover span {
    color: var(--primary);
  }
  .person .unnamed {
    color: var(--fg-subtle);
  }
  .person span {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .center {
    display: grid;
    place-items: center;
    padding: 48px;
  }
</style>
