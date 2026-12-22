<script lang="ts">
  import { mdiDeleteOutline, mdiImageAlbum, mdiPencilOutline, mdiPlus } from '@mdi/js';
  import { api, errorMessage, mediaUrl } from '../lib/api';
  import ErrorState from '../lib/components/ErrorState.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import { emitChange, onChange } from '../lib/stores/changes';
  import { confirmDialog, promptDialog } from '../lib/stores/dialogs.svelte';
  import { href, router } from '../lib/stores/router.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import type { Album } from '../lib/types';
  import { formatShortDate } from '../lib/utils/date';

  let albums = $state<Album[] | null>(null);
  let loadError = $state<string | null>(null);

  function load() {
    api
      .listAlbums()
      .then((a) => {
        albums = a;
        loadError = null;
      })
      .catch((e) => {
        // Keep what is on screen; a failed refresh must not look like "no albums".
        if (albums === null) loadError = errorMessage(e);
        else toasts.error(errorMessage(e));
      });
  }

  function retry() {
    loadError = null;
    load();
  }

  $effect(() => {
    load();
    return onChange((c) => {
      if (c.type === 'albums' || c.type === 'reload' || c.type === 'trashed' || c.type === 'restored') load();
    });
  });

  async function create() {
    const name = await promptDialog({
      title: t.albums.createTitle,
      placeholder: t.albums.namePlaceholder,
      confirmLabel: t.common.create,
    });
    if (!name) return;
    try {
      const album = await api.createAlbum(name, []);
      emitChange({ type: 'albums' });
      router.navigate(`/albums/${album.id}`);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function rename(album: Album) {
    const name = await promptDialog({
      title: t.common.rename,
      placeholder: t.albums.namePlaceholder,
      initial: album.name,
      confirmLabel: t.common.save,
    });
    if (!name || name === album.name) return;
    try {
      await api.renameAlbum(album.id, name);
      emitChange({ type: 'albums' });
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function remove(album: Album) {
    const ok = await confirmDialog({
      title: t.albums.deleteTitle,
      body: t.albums.deleteBody(album.name),
      confirmLabel: t.common.delete,
      danger: true,
    });
    if (!ok) return;
    try {
      await api.deleteAlbum(album.id);
      emitChange({ type: 'albums' });
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
</script>

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.albums.title}</h1>
    <div class="spacer"></div>
    <button class="btn" onclick={create}><Icon path={mdiPlus} size={20} />{t.albums.create}</button>
  </div>

  {#if loadError !== null}
    <ErrorState title={t.albums.loadError} detail={loadError} onretry={retry} />
  {:else if albums === null}
    <div class="albums" role="status" aria-label={t.common.loading}>
      {#each { length: 6 } as _, i (i)}
        <div class="cover skeleton-block"></div>
      {/each}
    </div>
  {:else if albums.length === 0}
    <div class="empty-state">
      <Icon path={mdiImageAlbum} size={56} />
      <h2>{t.albums.empty}</h2>
      <p>{t.albums.emptyHint}</p>
      <button class="btn primary" onclick={create}><Icon path={mdiPlus} size={20} />{t.albums.create}</button>
    </div>
  {:else}
    <div class="albums">
      {#each albums as album (album.id)}
        <div class="album">
          <a class="cover" href={href(`/albums/${album.id}`)} tabindex="-1" aria-hidden="true">
            {#if album.coverId != null}
              <img src={mediaUrl('thumb', album.coverId)} alt="" loading="lazy" decoding="async" />
            {:else}
              <Icon path={mdiImageAlbum} size={48} />
            {/if}
          </a>
          <div class="tools">
            <button
              class="icon-btn"
              title={t.common.rename}
              aria-label={t.albums.renameOf(album.name || t.albums.untitled)}
              onclick={() => rename(album)}
            >
              <Icon path={mdiPencilOutline} size={20} />
            </button>
            <button
              class="icon-btn"
              title={t.albums.deleteTitle.replace('?', '')}
              aria-label={t.albums.deleteOf(album.name || t.albums.untitled)}
              onclick={() => remove(album)}
            >
              <Icon path={mdiDeleteOutline} size={20} />
            </button>
          </div>
          <a class="name" href={href(`/albums/${album.id}`)}>{album.name || t.albums.untitled}</a>
          <div class="meta muted">
            {t.common.items(album.count)} · {t.albums.updated(formatShortDate(album.updatedAt))}
          </div>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .albums {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 24px 16px;
  }
  .album {
    position: relative;
    min-width: 0;
  }
  .cover {
    display: grid;
    place-items: center;
    aspect-ratio: 1;
    border-radius: 16px;
    overflow: hidden;
    background: var(--tile-bg);
    color: var(--fg-subtle);
  }
  .cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    transition: transform 0.25s var(--ease-out);
  }
  @media (prefers-reduced-motion: reduce) {
    .cover img {
      transition: none;
    }
  }
  .album:hover .cover img {
    transform: scale(1.04);
  }
  .tools {
    position: absolute;
    top: 8px;
    right: 8px;
    display: flex;
    gap: 4px;
    opacity: 0;
    transition: opacity 0.15s;
  }
  .album:hover .tools,
  .tools:focus-within {
    opacity: 1;
  }
  .tools .icon-btn {
    width: 34px;
    height: 34px;
    background: rgba(0, 0, 0, 0.5);
    color: #fff;
  }
  .tools .icon-btn:hover {
    background: rgba(0, 0, 0, 0.75);
  }
  .name {
    display: block;
    margin-top: 10px;
    font-weight: 600;
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 13px;
  }
</style>
