<script lang="ts">
  import { api, mediaUrl } from '../api';
  import { t } from '../i18n';
  import { onChange } from '../stores/changes';
  import type { Memory } from '../types';
  import { todayString } from '../utils/date';
  import MemoryViewer from './MemoryViewer.svelte';

  let memories = $state<Memory[]>([]);
  let openAt = $state<number | null>(null);

  function load() {
    api
      .memories(todayString())
      .then((m) => (memories = m.filter((x) => x.assets.length > 0)))
      .catch(() => (memories = []));
  }

  $effect(() => {
    load();
    return onChange((c) => {
      if (c.type === 'reload' || c.type === 'trashed' || c.type === 'restored' || c.type === 'deleted') load();
    });
  });
</script>

{#if memories.length}
  <div class="strip">
    <h2>{t.memories.title}</h2>
    <div class="cards">
      {#each memories as m, i (m.year)}
        <button class="card" onclick={() => (openAt = i)}>
          <img src={mediaUrl('thumb', m.assets[0].id)} alt="" loading="lazy" decoding="async" />
          <span class="label">
            {t.memories.yearsAgo(m.yearsAgo)}
            <span class="count">{t.common.items(m.assets.length)}</span>
          </span>
        </button>
      {/each}
    </div>
  </div>
{/if}

{#if openAt !== null}
  <MemoryViewer {memories} start={openAt} onclose={() => (openAt = null)} />
{/if}

<style>
  .strip {
    padding: 16px 72px 4px 24px;
  }
  h2 {
    margin: 0 0 10px;
    font-size: 14px;
    font-weight: 600;
    color: var(--fg-muted);
  }
  .cards {
    display: flex;
    gap: 8px;
    overflow-x: auto;
    scrollbar-width: none;
    padding-bottom: 4px;
  }
  .card {
    position: relative;
    flex: none;
    width: 132px;
    height: 172px;
    border: 0;
    padding: 0;
    border-radius: 12px;
    overflow: hidden;
    cursor: pointer;
    background: var(--tile-bg);
  }
  .card img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    transition: transform 0.25s var(--ease-out);
  }
  .card:focus-visible {
    outline-offset: -3px;
    outline-color: #fff;
    box-shadow: inset 0 0 0 5px var(--primary);
  }
  .card:hover img {
    transform: scale(1.04);
  }
  .card::after {
    content: '';
    position: absolute;
    inset: 0;
    background: linear-gradient(to top, rgba(0, 0, 0, 0.65), transparent 55%);
  }
  .label {
    position: absolute;
    left: 12px;
    bottom: 10px;
    z-index: 1;
    color: #fff;
    font-weight: 600;
    font-size: 14px;
    line-height: 1.3;
    text-align: left;
  }
  .count {
    display: block;
    font-size: 12px;
    font-weight: 400;
    color: rgba(255, 255, 255, 0.85);
    font-variant-numeric: tabular-nums;
  }
  @media (prefers-reduced-motion: reduce) {
    .card img {
      transition: none;
    }
  }
</style>
