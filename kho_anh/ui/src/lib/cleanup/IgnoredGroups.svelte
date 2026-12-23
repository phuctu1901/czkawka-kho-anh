<script lang="ts">
  import { mdiAlertOutline, mdiEyeOffOutline, mdiEyeOutline, mdiRefresh } from '@mdi/js';
  import { untrack } from 'svelte';
  import { api, errorMessage } from '../api';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import { toasts } from '../stores/toasts.svelte';
  import { listNav, viewer } from '../stores/viewer.svelte';
  import type { DuplicateGroup, GroupAsset, GroupTool, SimilarGroup } from '../types';
  import { formatBytes } from '../utils/format';
  import Thumb from './Thumb.svelte';

  /**
   * The groups the user dismissed with "Bỏ qua nhóm", closed by default at the foot of the page.
   * `revision` changes whenever the stored groups may have changed; `onrestored` runs after one came back.
   */
  let {
    tool,
    revision,
    onrestored,
  }: {
    tool: GroupTool;
    revision: number;
    onrestored: () => void;
  } = $props();

  type Group = (DuplicateGroup | SimilarGroup) & { size?: number };
  /** Thumbnails shown per group before the rest is summed up as "+n". */
  const MAX_THUMBS = 8;

  let groups = $state<Group[] | null>(null);
  let loadError = $state<string | null>(null);
  let busyId = $state<number | null>(null);
  let token = 0;

  $effect(() => {
    void revision;
    untrack(() => void load());
  });

  async function load() {
    const mine = ++token;
    try {
      const res = await api.cleanupIgnoredGroups(tool);
      if (mine !== token) return;
      groups = res.groups;
      loadError = null;
    } catch (e) {
      if (mine === token) loadError = errorMessage(e);
    }
  }

  function meta(g: Group): string {
    const parts = [t.cleanup.groupFiles(g.assets.length)];
    if (g.size != null) parts.push(t.cleanup.groupEach(formatBytes(g.size)));
    return parts.join(' · ');
  }

  async function restore(g: Group) {
    busyId = g.id;
    try {
      await api.cleanupUnignoreGroup(tool, g.id);
      groups = (groups ?? []).filter((x) => x.id !== g.id);
      toasts.show(t.cleanup.ignored.restored);
      onrestored();
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busyId = null;
    }
  }

  function open(g: Group, a: GroupAsset) {
    viewer.open(a, listNav(() => g.assets));
  }
</script>

{#if loadError}
  <div class="notice danger">
    <Icon path={mdiAlertOutline} size={18} />
    <div class="selectable grow"><strong>{t.cleanup.ignored.loadError}</strong><br />{loadError}</div>
    <button class="btn" onclick={load}><Icon path={mdiRefresh} size={18} />{t.common.retry}</button>
  </div>
{:else if groups && groups.length > 0}
  <details class="ignored">
    <summary>
      <Icon path={mdiEyeOffOutline} size={18} />
      {t.cleanup.ignored.title}
      <span class="pill tabular">{groups.length.toLocaleString(t.locale)}</span>
    </summary>
    <p class="muted small">{t.cleanup.ignored.hint}</p>
    <ul class="row-list">
      {#each groups as g (g.id)}
        <li>
          <div class="thumbs">
            {#each g.assets.slice(0, MAX_THUMBS) as a (a.id)}
              <div class="cell">
                <Thumb
                  assetId={a.id}
                  broken={a.broken}
                  offline={a.offline}
                  video={a.kind === 'video'}
                  label={a.fileName}
                  onopen={() => open(g, a)}
                />
              </div>
            {/each}
            {#if g.assets.length > MAX_THUMBS}
              <span class="more muted small tabular">+{(g.assets.length - MAX_THUMBS).toLocaleString(t.locale)}</span>
            {/if}
          </div>
          <span class="muted small meta">{meta(g)}</span>
          <button class="btn" disabled={busyId != null} title={t.cleanup.ignored.restoreHint} onclick={() => restore(g)}>
            <Icon path={mdiEyeOutline} size={18} />{t.cleanup.ignored.restore}
          </button>
        </li>
      {/each}
    </ul>
  </details>
{/if}

<style>
  .ignored {
    margin-top: 24px;
    max-width: 960px;
  }
  .ignored > summary {
    display: flex;
    align-items: center;
    gap: 8px;
    width: fit-content;
    padding: 8px 10px 8px 6px;
    border-radius: 8px;
    color: var(--fg-muted);
    font-weight: 500;
    list-style: none;
  }
  .ignored > summary::-webkit-details-marker {
    display: none;
  }
  .ignored > summary:hover {
    background: var(--bg-hover);
  }
  .ignored[open] > summary {
    color: var(--fg);
  }
  p {
    margin: 4px 6px 12px;
    max-width: 70ch;
  }
  .row-list > li {
    padding: 8px 10px;
    flex-wrap: wrap;
  }
  .thumbs {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
  }
  .cell {
    width: 56px;
    flex: none;
  }
  .more {
    padding: 0 6px;
  }
  .meta {
    flex: none;
  }
  .row-list .btn {
    height: 34px;
    padding: 0 14px;
    flex: none;
  }
  .notice {
    margin-top: 24px;
    max-width: 760px;
    align-items: center;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
