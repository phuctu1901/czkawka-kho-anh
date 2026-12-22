<script lang="ts">
  import { mdiCogOutline, mdiHarddiskRemove, mdiImageMultipleOutline } from '@mdi/js';
  import Icon from '../lib/components/Icon.svelte';
  import Progress from '../lib/components/Progress.svelte';
  import { t } from '../lib/i18n';
  import MemoryStrip from '../lib/memories/MemoryStrip.svelte';
  import { library } from '../lib/stores/library.svelte';
  import { href } from '../lib/stores/router.svelte';
  import Timeline from '../lib/timeline/Timeline.svelte';
  import { TimelineModel } from '../lib/timeline/model.svelte';

  const model = new TimelineModel({});
  const status = $derived(library.status);
</script>

<h1 class="visually-hidden">{t.nav.photos}</h1>
<Timeline {model}>
  {#snippet top()}
    <MemoryStrip />
  {/snippet}
  {#snippet empty()}
    {#if status?.running}
      <div class="empty-state">
        <Icon path={mdiImageMultipleOutline} size={56} />
        <h2>{t.timeline.scanningTitle}</h2>
        <p>{t.timeline.scanningHint}</p>
        <div class="scan">
          <Progress
            value={status.total > 0 ? status.done / status.total : null}
            label={t.timeline.scanningTitle}
            text={t.settings.stage[status.stage]}
          />
          <span class="muted tabular">
            {t.settings.stage[status.stage]}{status.total > 0 ? ` · ${t.jobs.files(status.done, status.total)}` : ''}
          </span>
        </div>
      </div>
    {:else if status?.offlineRoots.length}
      <div class="empty-state">
        <Icon path={mdiHarddiskRemove} size={56} />
        <h2>{t.shell.offlineTitle}</h2>
        <p>{t.timeline.offlineEmptyHint}</p>
        <a class="btn" href={href('/settings')}><Icon path={mdiCogOutline} size={20} />{t.timeline.openSettings}</a>
      </div>
    {:else}
      <div class="empty-state">
        <Icon path={mdiImageMultipleOutline} size={56} />
        <h2>{t.timeline.empty}</h2>
        <p>{t.timeline.emptyHint}</p>
        <a class="btn primary" href={href('/settings')}><Icon path={mdiCogOutline} size={20} />{t.timeline.openSettings}</a>
      </div>
    {/if}
  {/snippet}
</Timeline>

<style>
  .scan {
    width: min(360px, 100%);
    display: flex;
    flex-direction: column;
    gap: 8px;
    font-size: 13px;
  }
</style>
