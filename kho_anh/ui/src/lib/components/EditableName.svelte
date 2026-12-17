<script lang="ts">
  // Click-to-edit text: Enter saves, Escape or blur without change cancels.
  let {
    value,
    placeholder,
    emptyLabel,
    onsave,
    class: klass = '',
  }: {
    value: string | null;
    placeholder: string;
    emptyLabel: string;
    onsave: (name: string) => void | Promise<void>;
    class?: string;
  } = $props();

  let editing = $state(false);
  let draft = $state('');

  function start(e: Event) {
    e.preventDefault();
    e.stopPropagation();
    draft = value ?? '';
    editing = true;
  }

  async function commit() {
    if (!editing) return;
    editing = false;
    const name = draft.trim();
    if (name && name !== (value ?? '')) await onsave(name);
  }

  function focus(node: HTMLInputElement) {
    node.focus();
    node.select();
  }
</script>

{#if editing}
  <input
    class="input edit {klass}"
    {placeholder}
    bind:value={draft}
    use:focus
    onblur={commit}
    onclick={(e) => e.stopPropagation()}
    onkeydown={(e) => {
      if (e.key === 'Enter') commit();
      else if (e.key === 'Escape') {
        e.stopPropagation();
        editing = false;
      }
    }}
  />
{:else}
  <button class="name {klass}" class:empty={!value} onclick={start}>{value || emptyLabel}</button>
{/if}

<style>
  .name {
    border: 0;
    background: transparent;
    padding: 2px 6px;
    border-radius: 6px;
    cursor: text;
    font-weight: 600;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name:hover {
    background: var(--bg-hover);
  }
  .name.empty {
    color: var(--fg-subtle);
    font-weight: 500;
  }
  .edit {
    height: 32px;
    width: 100%;
    text-align: inherit;
  }
</style>
