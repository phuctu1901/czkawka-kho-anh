<script lang="ts">
  import { mdiChevronLeft, mdiChevronRight } from '@mdi/js';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';

  /** `page` is zero-based. Renders nothing when everything fits on one page. */
  let {
    page,
    total,
    pageSize,
    disabled = false,
    onchange,
  }: {
    page: number;
    total: number;
    pageSize: number;
    disabled?: boolean;
    onchange: (page: number) => void;
  } = $props();

  const pages = $derived(Math.max(1, Math.ceil(total / pageSize)));
</script>

{#if pages > 1}
  <nav class="pager" aria-label={t.cleanup.pageOf(page + 1, pages)}>
    <button
      class="icon-btn"
      title={t.cleanup.prevPage}
      aria-label={t.cleanup.prevPage}
      disabled={disabled || page <= 0}
      onclick={() => onchange(page - 1)}
    >
      <Icon path={mdiChevronLeft} />
    </button>
    <span class="muted">{t.cleanup.pageOf(page + 1, pages)}</span>
    <button
      class="icon-btn"
      title={t.cleanup.nextPage}
      aria-label={t.cleanup.nextPage}
      disabled={disabled || page >= pages - 1}
      onclick={() => onchange(page + 1)}
    >
      <Icon path={mdiChevronRight} />
    </button>
  </nav>
{/if}

<style>
  .pager {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
</style>
