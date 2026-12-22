<script lang="ts">
  import { mdiArrowLeft, mdiEyeOffOutline, mdiEyeOutline } from '@mdi/js';
  import { api, errorMessage, mediaUrl } from '../lib/api';
  import EditableName from '../lib/components/EditableName.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import { emitChange } from '../lib/stores/changes';
  import { href } from '../lib/stores/router.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';
  import Timeline from '../lib/timeline/Timeline.svelte';
  import { TimelineModel } from '../lib/timeline/model.svelte';
  import type { Person } from '../lib/types';

  let { id }: { id: number } = $props();

  let person = $state<Person | null | undefined>(undefined);
  const model = $derived(new TimelineModel({ personId: id }));

  $effect(() => {
    const personId = id;
    api
      .listPeople(true)
      .then((list) => (person = list.find((p) => p.id === personId) ?? null))
      .catch((e) => toasts.error(errorMessage(e)));
  });

  async function rename(name: string) {
    if (!person) return;
    try {
      await api.renamePerson(person.id, name);
      person.name = name;
      emitChange({ type: 'people' });
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function toggleHidden() {
    if (!person) return;
    try {
      await api.setPersonHidden(person.id, !person.hidden);
      person.hidden = !person.hidden;
      emitChange({ type: 'people' });
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
</script>

{#if person === null}
  <div class="empty-state">
    <h2>{t.people.notFound}</h2>
    <a class="btn" href={href('/people')}>{t.people.backToList}</a>
  </div>
{:else}
  {#key model}
    <Timeline {model}>
      {#snippet top()}
        <div class="page-header timeline-header">
          <a class="icon-btn" href={href('/people')} aria-label={t.people.backToList} title={t.people.backToList}>
            <Icon path={mdiArrowLeft} />
          </a>
          <h1 class="visually-hidden">{person?.name || t.people.title}</h1>
          {#if person}
            <img class="face" src={mediaUrl('face', person.coverFaceId)} alt="" />
            <div class="title-block">
              <EditableName
                class="person-name"
                value={person.name}
                placeholder={t.people.namePlaceholder}
                emptyLabel={t.people.unnamed}
                onsave={rename}
              />
              <span class="muted count">{t.people.faces(person.faceCount)}</span>
            </div>
            <div class="spacer"></div>
            <button class="btn ghost" onclick={toggleHidden}>
              <Icon path={person.hidden ? mdiEyeOutline : mdiEyeOffOutline} size={20} />
              {person.hidden ? t.people.unhide : t.people.hide}
            </button>
          {/if}
        </div>
      {/snippet}
    </Timeline>
  {/key}
{/if}

<style>
  .face {
    width: 64px;
    height: 64px;
    border-radius: 50%;
    object-fit: cover;
    background: var(--tile-bg);
  }
  .title-block {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    min-width: 0;
  }
  .title-block :global(.person-name) {
    font-size: 22px;
  }
  .count {
    padding-left: 6px;
    font-size: 13px;
  }
</style>
