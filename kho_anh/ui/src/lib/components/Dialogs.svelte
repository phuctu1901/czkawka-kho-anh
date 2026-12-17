<script lang="ts">
  import { mdiImageAlbum, mdiPlus } from '@mdi/js';
  import { api, errorMessage, mediaUrl } from '../api';
  import { t } from '../i18n';
  import { emitChange } from '../stores/changes';
  import { dialogs } from '../stores/dialogs.svelte';
  import { toasts } from '../stores/toasts.svelte';
  import type { Album } from '../types';
  import Icon from './Icon.svelte';
  import Modal from './Modal.svelte';

  let albums = $state<Album[] | null>(null);
  let newName = $state('');
  let creating = $state(false);
  let promptValue = $state('');

  $effect(() => {
    if (dialogs.albumReq) {
      albums = null;
      newName = '';
      api
        .listAlbums()
        .then((a) => (albums = a))
        .catch((e) => {
          albums = [];
          toasts.error(errorMessage(e));
        });
    }
  });

  $effect(() => {
    if (dialogs.promptReq) promptValue = dialogs.promptReq.initial;
  });

  async function createAndPick() {
    const name = newName.trim();
    if (!name || !dialogs.albumReq) return;
    creating = true;
    try {
      // Created empty; the caller adds the selected assets right after.
      const album = await api.createAlbum(name, []);
      emitChange({ type: 'albums' });
      dialogs.albumReq?.resolve({ id: album.id, name: album.name });
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      creating = false;
    }
  }

  function submitPrompt(e: SubmitEvent) {
    e.preventDefault();
    const v = promptValue.trim();
    if (v) dialogs.promptReq?.resolve(v);
  }
</script>

{#if dialogs.confirmReq}
  {@const req = dialogs.confirmReq}
  <Modal title={req.title} onclose={() => req.resolve(false)}>
    <p class="text">{req.body}</p>
    {#snippet actions()}
      <button class="btn ghost" onclick={() => req.resolve(false)}>{t.common.cancel}</button>
      <button class="btn {req.danger ? 'danger' : 'primary'}" onclick={() => req.resolve(true)}>
        {req.confirmLabel ?? t.common.confirm}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if dialogs.promptReq}
  {@const req = dialogs.promptReq}
  <Modal title={req.title} onclose={() => req.resolve(null)}>
    <form id="prompt-form" onsubmit={submitPrompt}>
      <input class="input wide" placeholder={req.placeholder} bind:value={promptValue} />
    </form>
    {#snippet actions()}
      <button class="btn ghost" onclick={() => req.resolve(null)}>{t.common.cancel}</button>
      <button class="btn primary" type="submit" form="prompt-form" disabled={!promptValue.trim()}>
        {req.confirmLabel}
      </button>
    {/snippet}
  </Modal>
{/if}

{#if dialogs.albumReq}
  {@const req = dialogs.albumReq}
  <Modal title={t.albumPicker.title} onclose={() => req.resolve(null)} width={420}>
    <form
      class="new-album"
      onsubmit={(e) => {
        e.preventDefault();
        void createAndPick();
      }}
    >
      <span class="new-icon"><Icon path={mdiPlus} /></span>
      <input class="input" placeholder={t.albumPicker.newAlbum} bind:value={newName} />
      <button class="btn primary" type="submit" disabled={!newName.trim() || creating}>{t.common.create}</button>
    </form>
    <div class="album-list">
      {#if albums === null}
        <div class="center"><div class="spinner"></div></div>
      {:else if albums.length === 0}
        <p class="muted center">{t.albumPicker.empty}</p>
      {:else}
        {#each albums as album (album.id)}
          <button class="album-row" onclick={() => req.resolve({ id: album.id, name: album.name })}>
            <span class="cover">
              {#if album.coverId != null}
                <img src={mediaUrl('thumb', album.coverId)} alt="" loading="lazy" decoding="async" />
              {:else}
                <Icon path={mdiImageAlbum} />
              {/if}
            </span>
            <span class="meta">
              <span class="name">{album.name || t.albums.untitled}</span>
              <span class="muted small">{t.common.items(album.count)}</span>
            </span>
          </button>
        {/each}
      {/if}
    </div>
  </Modal>
{/if}

<style>
  .text {
    margin: 0;
    color: var(--fg-muted);
    white-space: pre-line;
  }
  .wide {
    width: 100%;
  }
  .new-album {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 12px;
  }
  .new-album .input {
    flex: 1;
  }
  .new-icon {
    width: 48px;
    height: 48px;
    border-radius: 10px;
    display: grid;
    place-items: center;
    background: var(--primary-soft);
    color: var(--primary);
    flex: none;
  }
  .album-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 50vh;
    overflow-y: auto;
  }
  .album-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px;
    border: 0;
    border-radius: 12px;
    background: transparent;
    cursor: pointer;
    text-align: left;
  }
  .album-row:hover {
    background: var(--bg-hover);
  }
  .cover {
    width: 48px;
    height: 48px;
    border-radius: 10px;
    overflow: hidden;
    background: var(--tile-bg);
    display: grid;
    place-items: center;
    color: var(--fg-subtle);
    flex: none;
  }
  .cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .small {
    font-size: 12px;
  }
  .center {
    display: grid;
    place-items: center;
    padding: 24px;
    text-align: center;
  }
</style>
