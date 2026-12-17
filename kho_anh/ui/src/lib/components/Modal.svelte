<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title,
    onclose,
    children,
    actions,
    width = 440,
  }: {
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
    width?: number;
  } = $props();

  let panel: HTMLDivElement | undefined = $state();

  $effect(() => {
    const first = panel?.querySelector<HTMLElement>('input, button.primary, button');
    first?.focus();
  });

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.stopPropagation();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onpointerdown={(e) => e.target === e.currentTarget && onclose()} onkeydown={onKeydown}>
  <div class="panel" role="dialog" aria-modal="true" aria-label={title} style="width: {width}px" bind:this={panel}>
    <h2>{title}</h2>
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
  }
  h2 {
    margin: 0 0 12px;
    font-size: 18px;
    font-weight: 600;
  }
  .body {
    overflow-y: auto;
    min-height: 0;
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 20px;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
</style>
