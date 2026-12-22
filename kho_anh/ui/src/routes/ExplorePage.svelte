<script lang="ts">
  import { mdiCreationOutline, mdiMapOutline } from '@mdi/js';
  import { api, mediaUrl } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import { library } from '../lib/stores/library.svelte';
  import { href } from '../lib/stores/router.svelte';
  import type { Person } from '../lib/types';

  let people = $state<Person[]>([]);

  $effect(() => {
    api.listPeople(false).then((p) => (people = p.slice(0, 12))).catch(() => {});
  });
</script>

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.explore.title}</h1>
  </div>

  {#if library.ml && !library.ml.modelsReady}
    <a class="hint card" href={href('/settings')}>
      <Icon path={mdiCreationOutline} />
      <span>{t.explore.aiHint}</span>
    </a>
  {/if}

  {#if people.length}
    <section>
      <div class="section-head">
        <h2>{t.explore.people}</h2>
        <a class="see-all" href={href('/people')}>{t.explore.seeAll}</a>
      </div>
      <div class="people">
        {#each people as p (p.id)}
          <a class="person" href={href(`/people/${p.id}`)} aria-label={p.name || t.people.unnamedPerson}>
            <img src={mediaUrl('face', p.coverFaceId)} alt="" loading="lazy" decoding="async" />
            <span>{p.name ?? ''}</span>
          </a>
        {/each}
      </div>
    </section>
  {/if}

  <section>
    <div class="section-head">
      <h2>{t.explore.places}</h2>
    </div>
    <a class="map-card" href={href('/map')}>
      <Icon path={mdiMapOutline} size={40} />
      <span>{t.explore.openMap}</span>
    </a>
  </section>

  <p class="muted prompt">{t.explore.prompt}</p>
</div>

<style>
  section {
    margin-bottom: 32px;
  }
  .section-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 12px;
  }
  h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .see-all {
    color: var(--primary);
    font-weight: 600;
    font-size: 13px;
  }
  .hint {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 24px;
    color: var(--primary);
    background: var(--primary-soft);
    border-color: transparent;
  }
  .people {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(112px, 1fr));
    gap: 16px;
  }
  .person {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-weight: 500;
  }
  .person img {
    width: 100%;
    max-width: 120px;
    aspect-ratio: 1;
    border-radius: 18px;
    object-fit: cover;
    background: var(--tile-bg);
  }
  .person span {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .map-card {
    display: flex;
    align-items: center;
    gap: 16px;
    height: 120px;
    max-width: 420px;
    padding: 0 28px;
    border-radius: 18px;
    background: var(--bg-muted);
    color: var(--primary);
    font-weight: 600;
    font-size: 16px;
  }
  .map-card:hover {
    background: var(--bg-hover);
  }
  .prompt {
    font-size: 13px;
  }
</style>
