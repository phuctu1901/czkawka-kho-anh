<script lang="ts">
  import { mdiArrowLeft, mdiDeleteOutline, mdiImageAlbum, mdiPencilOutline } from '@mdi/js';
  import { api, errorMessage } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import { emitChange, onChange } from '../lib/stores/changes';
  import { confirmDialog, promptDialog } from '../lib/stores/dialogs.svelte';
  import { href, router } from '../lib/stores/router.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import Timeline from '../lib/timeline/Timeline.svelte';
  import { TimelineModel } from '../lib/timeline/model.svelte';
  import type { Album } from '../lib/types';

  let { id }: { id: number } = $props();

  let album = $state<Album | null | undefined>(undefined);
  const model = $derived(new TimelineModel({ albumId: id }));

  function load(albumId: number) {
    api
      .listAlbums()
      .then((list) => (album = list.find((a) => a.id === albumId) ?? null))
      .catch((e) => toasts.error(errorMessage(e)));
  }

  $effect(() => {
    const albumId = id;
    load(albumId);
    return onChange((c) => c.type === 'albums' && load(albumId));
  });

  async function rename() {
    if (!album) return;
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

  async function remove() {
    if (!album) return;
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
      router.navigate('/albums');
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
</script>

{#if album === null}
  <div class="empty-state">
    <h2>{t.albums.notFound}</h2>
    <a class="btn" href={href('/albums')}>{t.albums.backToList}</a>
  </div>
{:else}
  {#key model}
    <Timeline {model} context={{ kind: 'album', albumId: id }}>
      {#snippet top()}
        <div class="page-header timeline-header">
          <a class="icon-btn" href={href('/albums')} aria-label={t.albums.backToList} title={t.albums.backToList}>
            <Icon path={mdiArrowLeft} />
          </a>
          <div class="title-block">
            <h1 class="album-title">{album?.name || t.albums.untitled}</h1>
            {#if album}<span class="muted">{t.common.items(album.count)}</span>{/if}
          </div>
          <div class="spacer"></div>
          <button class="icon-btn" title={t.albums.renameAction} aria-label={t.albums.renameAction} onclick={rename}>
            <Icon path={mdiPencilOutline} />
          </button>
          <button class="icon-btn" title={t.albums.deleteAction} aria-label={t.albums.deleteAction} onclick={remove}>
            <Icon path={mdiDeleteOutline} />
          </button>
        </div>
      {/snippet}
      {#snippet empty()}
        <div class="empty-state">
          <Icon path={mdiImageAlbum} size={56} />
          <h2>{t.albums.emptyAlbum}</h2>
          <p>{t.albums.emptyAlbumHint}</p>
          <a class="btn primary" href={href('/photos')}>{t.albums.goToPhotos}</a>
        </div>
      {/snippet}
    </Timeline>
  {/key}
{/if}

<style>
  .title-block {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .album-title {
    margin: 0;
    font-size: 22px;
    font-weight: 600;
    letter-spacing: -0.01em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
