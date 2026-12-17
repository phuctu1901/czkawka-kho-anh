<script lang="ts">
  import { mdiAccountMultipleOutline, mdiCheckCircle, mdiEyeOffOutline, mdiEyeOutline, mdiMerge } from '@mdi/js';
  import { api, errorMessage, mediaUrl } from '../lib/api';
  import EditableName from '../lib/components/EditableName.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import { onChange } from '../lib/stores/changes';
  import { confirmDialog } from '../lib/stores/dialogs.svelte';
  import { href, router } from '../lib/stores/router.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import type { Person } from '../lib/types';

  let people = $state<Person[] | null>(null);
  let showHidden = $state(false);
  let merging = $state(false);
  /** Ordered: the first picked person is the merge target. */
  let picked = $state<number[]>([]);

  function load() {
    api
      .listPeople(showHidden)
      .then((p) => (people = p))
      .catch((e) => {
        people = [];
        toasts.error(errorMessage(e));
      });
  }

  $effect(() => {
    void showHidden;
    load();
  });
  $effect(() => onChange((c) => (c.type === 'people' || c.type === 'reload') && load()));

  async function rename(p: Person, name: string) {
    try {
      await api.renamePerson(p.id, name);
      p.name = name;
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function toggleHidden(p: Person) {
    try {
      await api.setPersonHidden(p.id, !p.hidden);
      load();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  function onCardClick(e: MouseEvent, p: Person) {
    if (!merging) return;
    e.preventDefault();
    picked = picked.includes(p.id) ? picked.filter((x) => x !== p.id) : [...picked, p.id];
  }

  async function merge() {
    if (picked.length < 2 || !people) return;
    const [targetId, ...sourceIds] = picked;
    const target = people.find((p) => p.id === targetId);
    const ok = await confirmDialog({
      title: t.people.mergeConfirmTitle,
      body: t.people.mergeConfirmBody(target?.name || t.people.unnamed, picked.length),
      confirmLabel: t.people.merge,
    });
    if (!ok) return;
    try {
      await api.mergePeople(targetId, sourceIds);
      merging = false;
      picked = [];
      load();
      router.navigate(`/people/${targetId}`);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
</script>

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.people.title}</h1>
    {#if people}<span class="muted">{people.length.toLocaleString(t.locale)}</span>{/if}
    <div class="spacer"></div>
    <label class="toggle">
      <input type="checkbox" bind:checked={showHidden} />
      {t.people.showHidden}
    </label>
    {#if merging}
      <button class="btn ghost" onclick={() => ((merging = false), (picked = []))}>{t.common.cancel}</button>
      <button class="btn primary" disabled={picked.length < 2} onclick={merge}>
        <Icon path={mdiMerge} size={20} />{t.people.mergeAction(picked.length)}
      </button>
    {:else}
      <button class="btn" disabled={!people || people.length < 2} onclick={() => (merging = true)}>
        <Icon path={mdiMerge} size={20} />{t.people.merge}
      </button>
    {/if}
  </div>
  {#if merging}
    <p class="muted hint">{t.people.mergeHint}</p>
  {/if}

  {#if people === null}
    <div class="empty-state"><div class="spinner"></div></div>
  {:else if people.length === 0}
    <div class="empty-state">
      <Icon path={mdiAccountMultipleOutline} size={56} />
      <h2>{t.people.empty}</h2>
      <p>{t.people.emptyHint}</p>
      <a class="btn" href={href('/settings')}>{t.nav.settings}</a>
    </div>
  {:else}
    <div class="people">
      {#each people as p (p.id)}
        {@const order = picked.indexOf(p.id)}
        <div class="person" class:hidden-person={p.hidden} class:picked={order >= 0}>
          <a class="face" href={href(`/people/${p.id}`)} onclick={(e) => onCardClick(e, p)}>
            <img src={mediaUrl('face', p.coverFaceId)} alt="" loading="lazy" decoding="async" />
            {#if order >= 0}
              <span class="pick"><Icon path={mdiCheckCircle} size={28} /></span>
            {/if}
            {#if p.hidden}<span class="hidden-badge">{t.people.hiddenBadge}</span>{/if}
          </a>
          {#if !merging}
            <button
              class="icon-btn hide-btn"
              title={p.hidden ? t.people.unhide : t.people.hide}
              aria-label={p.hidden ? t.people.unhide : t.people.hide}
              onclick={() => toggleHidden(p)}
            >
              <Icon path={p.hidden ? mdiEyeOutline : mdiEyeOffOutline} size={18} />
            </button>
          {/if}
          <EditableName
            value={p.name}
            placeholder={t.people.namePlaceholder}
            emptyLabel={t.people.unnamed}
            onsave={(name) => rename(p, name)}
          />
          <span class="count muted">{t.people.faces(p.faceCount)}</span>
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .toggle {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--fg-muted);
    cursor: pointer;
    margin-right: 8px;
  }
  .hint {
    margin: -4px 0 16px;
  }
  .people {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(140px, 1fr));
    gap: 24px 16px;
  }
  .person {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    min-width: 0;
  }
  .face {
    position: relative;
    width: 100%;
    max-width: 160px;
    aspect-ratio: 1;
    border-radius: 50%;
    overflow: hidden;
    background: var(--tile-bg);
    margin-bottom: 8px;
    transition: transform 0.15s;
  }
  .face img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .face:hover {
    transform: scale(1.03);
  }
  .picked .face {
    outline: 4px solid var(--primary);
    outline-offset: 2px;
  }
  .pick {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgba(0, 0, 0, 0.35);
    color: #fff;
  }
  .hidden-person .face img {
    opacity: 0.45;
  }
  .hidden-badge {
    position: absolute;
    left: 50%;
    bottom: 12px;
    transform: translateX(-50%);
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    background: rgba(0, 0, 0, 0.6);
    color: #fff;
  }
  .hide-btn {
    position: absolute;
    top: 0;
    right: 6px;
    width: 32px;
    height: 32px;
    background: var(--bg-elevated);
    box-shadow: var(--shadow);
    opacity: 0;
    transition: opacity 0.15s;
  }
  .person:hover .hide-btn,
  .hide-btn:focus-visible {
    opacity: 1;
  }
  .count {
    font-size: 12px;
  }
</style>
