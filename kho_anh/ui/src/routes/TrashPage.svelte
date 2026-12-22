<script lang="ts">
  import { mdiDeleteForeverOutline, mdiHistory, mdiTrashCanOutline } from '@mdi/js';
  import * as actions from '../lib/actions';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import Timeline from '../lib/timeline/Timeline.svelte';
  import { TimelineModel } from '../lib/timeline/model.svelte';

  const model = new TimelineModel({ trashed: true });
  let busy = $state(false);

  async function restoreAll() {
    busy = true;
    try {
      const all = await model.allAssets();
      await actions.restore(all.map((a) => a.id));
    } finally {
      busy = false;
    }
  }

  async function emptyAll() {
    busy = true;
    try {
      await actions.emptyTrash(null, model.totalCount);
    } finally {
      busy = false;
    }
  }
</script>

<Timeline {model} context={{ kind: 'trash' }}>
  {#snippet top()}
    <div class="page-header timeline-header">
      <h1 class="page-title">{t.trash.title}</h1>
      {#if model.status === 'ready'}<span class="muted">{t.common.items(model.totalCount)}</span>{/if}
      <div class="spacer"></div>
      {#if model.totalCount > 0}
        <button class="btn ghost" disabled={busy} onclick={restoreAll}>
          <Icon path={mdiHistory} size={20} />{t.trash.restoreAll}
        </button>
        <button class="btn danger" disabled={busy} onclick={emptyAll}>
          <Icon path={mdiDeleteForeverOutline} size={20} />{t.trash.emptyAll}
        </button>
      {/if}
    </div>
    {#if model.totalCount > 0}
      <p class="trash-info">{t.trash.info}</p>
    {/if}
  {/snippet}
  {#snippet empty()}
    <div class="empty-state">
      <Icon path={mdiTrashCanOutline} size={56} />
      <h2>{t.trash.empty}</h2>
      <p>{t.trash.emptyHint}</p>
    </div>
  {/snippet}
</Timeline>

<style>
  .trash-info {
    margin: -4px 72px 8px 24px;
    max-width: 75ch;
    font-size: 13px;
    color: var(--fg-muted);
  }
</style>
