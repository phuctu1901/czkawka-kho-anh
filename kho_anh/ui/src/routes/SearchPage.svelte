<script lang="ts">
  import { mdiCreationOutline, mdiImageSearchOutline } from '@mdi/js';
  import { api, errorMessage } from '../lib/api';
  import AssetGrid from '../lib/components/AssetGrid.svelte';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import { applyToList, onChange } from '../lib/stores/changes';
  import { library } from '../lib/stores/library.svelte';
  import { href } from '../lib/stores/router.svelte';
  import type { AssetSummary } from '../lib/types';

  const LIMIT = 500;

  let { query }: { query: string } = $props();

  let results = $state<AssetSummary[] | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    const q = query.trim();
    results = null;
    error = null;
    if (!q) return;
    let cancelled = false;
    api
      .searchAssets(q, LIMIT)
      .then((r) => !cancelled && (results = r))
      .catch((e) => !cancelled && (error = errorMessage(e)));
    return () => {
      cancelled = true;
    };
  });

  $effect(() => onChange((c) => results && (results = applyToList(results, c))));
</script>

<div class="page">
  <div class="page-header">
    <h1 class="page-title">{t.explore.searchTitle}</h1>
  </div>

  {#if library.ml && !library.ml.modelsReady}
    <a class="hint" href={href('/settings')}>
      <Icon path={mdiCreationOutline} size={20} />
      <span>{t.explore.aiHint}</span>
    </a>
  {/if}

  {#if !query.trim()}
    <p class="muted">{t.explore.prompt}</p>
  {:else if error}
    <div class="empty-state"><h2>{error}</h2></div>
  {:else if results === null}
    <div class="empty-state"><div class="spinner"></div></div>
  {:else if results.length === 0}
    <div class="empty-state">
      <Icon path={mdiImageSearchOutline} size={56} />
      <h2>{t.explore.noResults(query)}</h2>
    </div>
  {:else}
    <p class="muted count">{t.explore.results(results.length, query)}</p>
    <AssetGrid assets={results} />
  {/if}
</div>

<style>
  .hint {
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 16px;
    padding: 10px 16px;
    border-radius: 12px;
    background: var(--primary-soft);
    color: var(--primary);
    font-size: 13px;
    font-weight: 500;
  }
  .count {
    margin: 0 0 12px;
  }
</style>
