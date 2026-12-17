<script lang="ts">
  import { mdiClose } from '@mdi/js';
  import { t } from '../i18n';
  import { toasts } from '../stores/toasts.svelte';
  import Icon from './Icon.svelte';
</script>

<div class="toasts" aria-live="polite">
  {#each toasts.items as toast (toast.id)}
    <div class="toast" class:error={toast.kind === 'error'}>
      <span>{toast.message}</span>
      <button class="icon-btn" aria-label={t.common.close} onclick={() => toasts.dismiss(toast.id)}>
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
    max-width: 560px;
    padding: 6px 6px 6px 18px;
    border-radius: 14px;
    background: #1f2133;
    color: #fff;
    box-shadow: var(--shadow);
    animation: rise 0.18s ease;
  }
  :global(.dark) .toast {
    background: #e8e8ec;
    color: #111;
  }
  .toast span {
    flex: 1;
  }
  .toast.error {
    background: var(--danger);
    color: #fff;
  }
  .icon-btn {
    width: 32px;
    height: 32px;
  }
  .icon-btn:hover {
    background: rgba(127, 127, 127, 0.25);
  }
  @keyframes rise {
    from {
      transform: translateY(8px);
      opacity: 0;
    }
  }
</style>
