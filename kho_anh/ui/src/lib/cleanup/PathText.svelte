<script lang="ts">
  /** A path on one line, shortened in the middle so the file name stays visible. Full path on hover. */
  let { path }: { path: string } = $props();

  const cut = $derived(path.lastIndexOf('/'));
  const head = $derived(cut > 0 ? path.slice(0, cut) : '');
  const tail = $derived(cut > 0 ? path.slice(cut) : path);
</script>

<span class="path mono selectable" title={path}><span class="head">{head}</span><span class="tail">{tail}</span></span>

<style>
  .path {
    display: flex;
    min-width: 0;
    max-width: 100%;
    font-size: 12px;
  }
  .head,
  .tail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .head {
    flex: 0 1 auto;
    color: var(--fg-muted);
  }
  /* Only the directory part gives way; the file name is cut last. */
  .tail {
    flex: 0 0 auto;
    max-width: 100%;
  }
</style>
