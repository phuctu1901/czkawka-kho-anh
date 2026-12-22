<script lang="ts">
  // The choices that shape an organize plan, and the button that previews it. Changing any of them
  // invalidates the plan on screen; the page owns that rule.
  import { mdiTableEye } from '@mdi/js';
  import type { Snippet } from 'svelte';
  import Icon from '../../components/Icon.svelte';
  import { t } from '../../i18n';
  import type { OrganizeLayout } from '../../types';
  import PathText from '../PathText.svelte';

  const LAYOUTS: OrganizeLayout[] = ['year', 'yearMonth', 'yearMonthDay'];

  let {
    layout = $bindable(),
    rootIndex = $bindable(),
    undatedFolder = $bindable(),
    includeVideos = $bindable(),
    roots,
    folderValid,
    hasPlan,
    planning,
    disabled,
    onpreview,
    children,
  }: {
    layout: OrganizeLayout;
    rootIndex: number;
    undatedFolder: string;
    includeVideos: boolean;
    roots: string[];
    folderValid: boolean;
    hasPlan: boolean;
    planning: boolean;
    disabled: boolean;
    onpreview: () => void;
    /** Shown under the preview button, e.g. why the last preview was refused. */
    children?: Snippet;
  } = $props();
</script>

<section class="card">
  <h2 class="card-title">{t.cleanup.organize.options}</h2>
  <p class="muted">{t.cleanup.organize.intro}</p>
  <div class="option-list">
    <div class="option plain">
      <div class="grow"><div class="opt-title">{t.cleanup.organize.layout}</div></div>
      <div class="segmented" role="radiogroup" aria-label={t.cleanup.organize.layout}>
        {#each LAYOUTS as l (l)}
          <button role="radio" aria-checked={layout === l} class:on={layout === l} onclick={() => (layout = l)}>
            {t.cleanup.organize.layouts[l]}
          </button>
        {/each}
      </div>
    </div>
    <div class="option plain">
      <div class="grow">
        <div class="opt-title">{t.cleanup.organize.root}</div>
        <div class="muted small">{t.cleanup.organize.rootHint}</div>
      </div>
      {#if roots.length > 1}
        <select class="input mono" aria-label={t.cleanup.organize.root} bind:value={rootIndex}>
          {#each roots as r, i (r)}<option value={i}>{r}</option>{/each}
        </select>
      {:else}
        <span class="root"><PathText path={roots[0] ?? ''} /></span>
      {/if}
    </div>
    <label class="option">
      <div class="grow">
        <div class="opt-title">{t.cleanup.organize.undated}</div>
        <div class="small" class:muted={folderValid} class:bad={!folderValid} role={folderValid ? undefined : 'alert'}>
          {folderValid ? t.cleanup.organize.undatedHint : t.cleanup.organize.undatedInvalid}
        </div>
      </div>
      <input class="input folder" bind:value={undatedFolder} aria-invalid={!folderValid} />
    </label>
    <label class="option">
      <div class="grow">
        <div class="opt-title">{t.cleanup.organize.includeVideos}</div>
        <div class="muted small">{t.cleanup.organize.includeVideosHint}</div>
      </div>
      <input class="switch" type="checkbox" role="switch" bind:checked={includeVideos} />
    </label>
  </div>
  <div class="actions">
    <button class="btn {hasPlan ? '' : 'primary'}" disabled={planning || !folderValid || disabled} onclick={onpreview}>
      <Icon path={mdiTableEye} size={20} />{hasPlan ? t.cleanup.organize.previewAgain : t.cleanup.organize.preview}
    </button>
    <span class="muted small" role="status">{planning ? t.cleanup.organize.planning : t.cleanup.organize.planHint}</span>
  </div>
  {#if children}{@render children()}{/if}
</section>

<style>
  p {
    margin: 0 0 12px;
  }
  .bad {
    color: var(--danger);
  }
  .folder {
    width: 220px;
    height: 36px;
  }
  select.input {
    max-width: 360px;
    height: 36px;
  }
  .root {
    max-width: 360px;
    min-width: 0;
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-top: 16px;
  }
</style>
