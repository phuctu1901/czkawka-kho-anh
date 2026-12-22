<script lang="ts">
  import { mdiAlertCircleOutline, mdiClose } from '@mdi/js';
  import { t } from '../i18n';
  import { toasts, type Toast } from '../stores/toasts.svelte';
  import Icon from './Icon.svelte';

  async function runAction(toast: Toast) {
    toasts.dismiss(toast.id);
    await toast.action?.run();
  }
</script>

<div class="toasts">
  {#each toasts.items as toast (toast.id)}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="toast"
      class:error={toast.kind === 'error'}
      role={toast.kind === 'error' ? 'alert' : 'status'}
      onpointerenter={() => toasts.hold(toast.id)}
      onpointerleave={() => toasts.release(toast.id)}
      onfocusin={() => toasts.hold(toast.id)}
      onfocusout={() => toasts.release(toast.id)}
    >
      {#if toast.kind === 'error'}<Icon path={mdiAlertCircleOutline} size={20} />{/if}
      <span class="message selectable">{toast.message}</span>
      {#if toast.action}
        <button class="action" onclick={() => runAction(toast)}>{toast.action.label}</button>
      {/if}
      <button class="icon-btn" aria-label={t.common.close} title={t.common.close} onclick={() => toasts.dismiss(toast.id)}>
        <Icon path={mdiClose} size={18} />
      </button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    left: 50%;
    bottom: 24px;
    transform: translateX(-50%);
    z-index: 500;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
    pointer-events: none;
  }
  .toast {
    pointer-events: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 260px;
    max-width: min(640px, calc(100vw - 48px));
    padding: 6px 6px 6px 18px;
    border-radius: 14px;
    background: var(--toast-bg);
    color: var(--toast-fg);
    box-shadow: var(--shadow);
    animation: rise 0.22s var(--ease-out);
  }
  .message {
    flex: 1;
    padding: 4px 0;
  }
  .toast.error {
    background: var(--danger-solid);
    color: var(--danger-solid-fg);
    padding-left: 12px;
  }
  .action {
    flex: none;
    height: 32px;
    padding: 0 12px;
    border: 0;
    border-radius: 999px;
    background: transparent;
    color: inherit;
    font-weight: 700;
    cursor: pointer;
    text-decoration: underline;
    text-underline-offset: 3px;
  }
  .action:hover,
  .icon-btn:hover {
    background: rgba(127, 127, 127, 0.25);
  }
  .icon-btn {
    width: 32px;
    height: 32px;
  }
  .toast :global(:focus-visible) {
    outline-color: currentColor;
  }
  @keyframes rise {
    from {
      transform: translateY(8px);
      opacity: 0;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .toast {
      animation: none;
    }
  }
</style>
