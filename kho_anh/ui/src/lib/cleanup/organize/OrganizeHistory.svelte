<script lang="ts">
  // Every organize run, newest first, each with its way back.
  import { mdiHistory, mdiRefresh, mdiUndoVariant } from '@mdi/js';
  import Icon from '../../components/Icon.svelte';
  import { t } from '../../i18n';
  import type { OrganizeRecord } from '../../types';
  import { formatShortDateTime } from '../../utils/date';
  import PathText from '../PathText.svelte';

  let {
    history,
    error,
    disabled,
    onretry,
    onundo,
  }: {
    /** `null` while loading. */
    history: OrganizeRecord[] | null;
    error: string | null;
    /** Undo has to wait while any job is moving or reading files. */
    disabled: boolean;
    onretry: () => void;
    onundo: (rec: OrganizeRecord) => void;
  } = $props();
</script>

<section class="card">
  <h2 class="card-title"><Icon path={mdiHistory} size={20} />{t.cleanup.organize.history}</h2>
  {#if error}
    <p class="muted selectable" role="alert">{t.cleanup.organize.historyError}: {error}</p>
    <button class="btn" onclick={onretry}><Icon path={mdiRefresh} size={20} />{t.common.retry}</button>
  {:else if history === null}
    <div class="center"><div class="spinner" role="status" aria-label={t.common.loading}></div></div>
  {:else if history.length === 0}
    <p class="muted">{t.cleanup.organize.historyEmpty}</p>
  {:else}
    <ul class="row-list">
      {#each history as rec (rec.id)}
        <li class:undone={rec.undone}>
          <div class="grow">
            <div class="rec-title">{formatShortDateTime(rec.startedAt)} · {t.cleanup.organize.historyItem(rec.moved)}</div>
            <PathText path={rec.root} />
          </div>
          {#if rec.undone}
            <span class="pill">{t.cleanup.organize.undone}</span>
          {:else}
            <button class="btn ghost" {disabled} onclick={() => onundo(rec)}>
              <Icon path={mdiUndoVariant} size={18} />{t.cleanup.organize.undo}
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  p {
    margin: 0 0 12px;
  }
  .center {
    display: grid;
    place-items: center;
    min-height: 120px;
  }
  .row-list {
    margin-top: 8px;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .undone .rec-title {
    color: var(--fg-muted);
    text-decoration: line-through;
  }
  .pill {
    margin-right: 8px;
  }
  .rec-title {
    font-weight: 500;
  }
</style>
