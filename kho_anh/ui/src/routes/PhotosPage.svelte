<script lang="ts">
  import { t } from '../lib/i18n';
  import MemoryStrip from '../lib/memories/MemoryStrip.svelte';
  import { href } from '../lib/stores/router.svelte';
  import Timeline from '../lib/timeline/Timeline.svelte';
  import { TimelineModel } from '../lib/timeline/model.svelte';

  const model = new TimelineModel({});
</script>

<Timeline {model}>
  {#snippet top()}
    <MemoryStrip />
  {/snippet}
  {#snippet empty()}
    <div class="empty-state">
      <h2>{t.timeline.empty}</h2>
      <p>{t.timeline.emptyHint}</p>
      <a class="btn primary" href={href('/settings')}>{t.nav.settings}</a>
    </div>
  {/snippet}
</Timeline>
