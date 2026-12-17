<script lang="ts">
  import { mdiHeartOutline } from '@mdi/js';
  import Icon from '../lib/components/Icon.svelte';
  import { t } from '../lib/i18n';
  import Timeline from '../lib/timeline/Timeline.svelte';
  import { TimelineModel } from '../lib/timeline/model.svelte';

  const model = new TimelineModel({ favorites: true });
</script>

<Timeline {model}>
  {#snippet top()}
    <div class="page-header timeline-header">
      <h1 class="page-title">{t.favorites.title}</h1>
      {#if model.status === 'ready'}<span class="muted">{t.common.items(model.totalCount)}</span>{/if}
    </div>
  {/snippet}
  {#snippet empty()}
    <div class="empty-state">
      <Icon path={mdiHeartOutline} size={56} />
      <h2>{t.favorites.empty}</h2>
      <p>{t.favorites.emptyHint}</p>
    </div>
  {/snippet}
</Timeline>
