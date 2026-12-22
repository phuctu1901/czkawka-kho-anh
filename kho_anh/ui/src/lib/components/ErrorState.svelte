<script lang="ts">
  // A page that could not load: says so in plain words, keeps the backend's message for
  // diagnosis, and offers the way forward. Never show an empty list in place of a failure.
  import { mdiAlertCircleOutline, mdiRefresh } from '@mdi/js';
  import { t } from '../i18n';
  import Icon from './Icon.svelte';

  let { title, detail = '', onretry }: { title: string; detail?: string; onretry?: () => void } = $props();
</script>

<div class="empty-state" role="alert">
  <Icon path={mdiAlertCircleOutline} size={56} />
  <h2>{title}</h2>
  <p>{t.common.errorHint}</p>
  {#if detail}<p class="detail selectable">{detail}</p>{/if}
  {#if onretry}
    <button class="btn" onclick={onretry}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
  {/if}
</div>
