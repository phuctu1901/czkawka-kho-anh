<script lang="ts">
  import { mdiClose } from '@mdi/js';
  import type { Snippet } from 'svelte';
  import { t } from '../i18n';
  import { trapFocus } from '../utils/focus';
  import Icon from './Icon.svelte';

  let {
    title,
    onclose,
    children,
    actions,
    width = 440,
    dismissable = true,
  }: {
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
    width?: number;
    /** `false` for a dialog that must be answered: no Esc, no click outside, no close button. */
    dismissable?: boolean;
  } = $props();

  const titleId = `modal-title-${Math.random().toString(36).slice(2, 8)}`;

  function onKeydown(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    // Esc belongs to this dialog alone, whether or not it may close.
    e.stopPropagation();
    e.preventDefault();
    if (dismissable) onclose();
  }
</script>

<svelte:window onkeydowncapture={onKeydown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onpointerdown={(e) => dismissable && e.target === e.currentTarget && onclose()}>
  <div
    class="panel"
    role="dialog"
    aria-modal="true"
    aria-labelledby={titleId}
    tabindex="-1"
    style="width: {width}px"
    use:trapFocus={'[data-autofocus], input:not([type=checkbox]), textarea, .actions .btn.ghost, .actions .btn'}
  >
    <header>
      <h2 id={titleId}>{title}</h2>
      {#if dismissable && !actions}
        <button class="icon-btn" aria-label={t.common.close} title={t.common.close} onclick={onclose}>
          <Icon path={mdiClose} size={20} />
        </button>
      {/if}
    </header>
    <div class="body">{@render children()}</div>
    {#if actions}
      <div class="actions">{@render actions()}</div>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 200;
    background: var(--overlay);
    display: grid;
    place-items: center;
    animation: fade 0.12s ease;
  }
  .panel {
    max-width: calc(100vw - 32px);
    max-height: calc(100vh - 64px);
    display: flex;
    flex-direction: column;
    background: var(--bg-elevated);
    color: var(--fg);
    border-radius: 20px;
    box-shadow: var(--shadow);
    padding: 24px;
    outline: none;
    animation: rise 0.2s var(--ease-out);
  }
  header {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    margin-bottom: 12px;
  }
  h2 {
    flex: 1;
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }
  header .icon-btn {
    width: 32px;
    height: 32px;
    margin: -4px -8px 0 0;
  }
  .body {
    overflow-y: auto;
    min-height: 0;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 20px;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px) scale(0.98);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .panel {
      animation: none;
    }
  }
</style>
