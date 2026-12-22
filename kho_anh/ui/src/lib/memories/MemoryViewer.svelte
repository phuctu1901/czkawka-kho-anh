<script lang="ts">
  import { mdiChevronLeft, mdiChevronRight, mdiClose, mdiPause, mdiPlay } from '@mdi/js';
  import { untrack } from 'svelte';
  import { mediaUrl } from '../api';
  import Icon from '../components/Icon.svelte';
  import { t } from '../i18n';
  import { viewer } from '../stores/viewer.svelte';
  import type { Memory } from '../types';
  import { formatDateTime } from '../utils/date';
  import { trapFocus } from '../utils/focus';

  const IMAGE_MS = 5000;

  let { memories, start, onclose }: { memories: Memory[]; start: number; onclose: () => void } = $props();

  let mi = $state(untrack(() => start));
  let ai = $state(0);
  let paused = $state(false);
  let progress = $state(0);

  const memory = $derived(memories[mi]);
  const asset = $derived(memory?.assets[ai]);
  const when = $derived(asset ? formatDateTime(asset.takenAt) : null);

  // Image auto-advance timer (videos advance on `ended`).
  $effect(() => {
    if (!asset || asset.kind === 'video' || paused || viewer.asset) return;
    let raf = 0;
    let last = performance.now();
    const tick = (now: number) => {
      progress += (now - last) / IMAGE_MS;
      last = now;
      if (progress >= 1) next();
      else raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  });

  function goto(m: number, a: number) {
    mi = m;
    ai = a;
    progress = 0;
  }

  function next() {
    if (ai + 1 < memory.assets.length) goto(mi, ai + 1);
    else if (mi + 1 < memories.length) goto(mi + 1, 0);
    else onclose();
  }

  function prev() {
    if (ai > 0) goto(mi, ai - 1);
    else if (mi > 0) goto(mi - 1, memories[mi - 1].assets.length - 1);
    else progress = 0;
  }

  function onKeydown(e: KeyboardEvent) {
    if (viewer.asset) return;
    if (e.key === 'Escape') onclose();
    else if (e.key === 'ArrowRight') next();
    else if (e.key === 'ArrowLeft') prev();
    else if (e.key === ' ') {
      // Space on a focused button presses that button.
      if (e.target instanceof HTMLElement && e.target.closest('button')) return;
      e.preventDefault();
      paused = !paused;
    } else return;
    e.stopPropagation();
  }

  function onStageClick(e: MouseEvent) {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (e.clientX - r.left < r.width * 0.3) prev();
    else next();
  }

  function onVideoTime(e: Event) {
    const v = e.currentTarget as HTMLVideoElement;
    if (v.duration) progress = v.currentTime / v.duration;
  }

  $effect(() => {
    // Keep a playing video in step with the pause button.
    void asset?.id;
    const v = document.querySelector<HTMLVideoElement>('.memory-video');
    if (!v) return;
    if (paused) v.pause();
    else void v.play().catch(() => {});
  });
</script>

<svelte:window onkeydown={onKeydown} />

<div class="memory force-dark" role="dialog" aria-modal="true" aria-label={t.memories.title} tabindex="-1" use:trapFocus>
  <header>
    <div class="title">
      <div class="years">{memory ? t.memories.yearsAgo(memory.yearsAgo) : ''}</div>
      {#if when}<div class="date">{when.date}</div>{/if}
    </div>
    <div class="buttons">
      <button
        class="icon-btn"
        aria-label={paused ? t.memories.play : t.memories.pause}
        title={`${paused ? t.memories.play : t.memories.pause} (${t.viewer.spaceKey})`}
        onclick={() => (paused = !paused)}
      >
        <Icon path={paused ? mdiPlay : mdiPause} />
      </button>
      <button class="icon-btn" aria-label={t.common.close} title={`${t.common.close} (Esc)`} onclick={onclose}>
        <Icon path={mdiClose} />
      </button>
    </div>
  </header>

  <div class="bars">
    {#each memory?.assets ?? [] as a, i (a.id)}
      <div class="bar">
        <div style="width: {i < ai ? 100 : i === ai ? Math.min(100, progress * 100) : 0}%"></div>
      </div>
    {/each}
  </div>

  {#if asset}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="stage" onclick={onStageClick}>
      {#key asset.id}
        {#if asset.kind === 'video'}
          <!-- svelte-ignore a11y_media_has_caption -->
          <video
            class="memory-video"
            src={mediaUrl('original', asset.id)}
            poster={mediaUrl('preview', asset.id)}
            autoplay
            playsinline
            ontimeupdate={onVideoTime}
            onended={next}
          ></video>
        {:else}
          <img src={mediaUrl('preview', asset.id)} alt="" draggable="false" />
        {/if}
      {/key}
    </div>
    <button
      class="open"
      onclick={() => {
        paused = true;
        viewer.open(asset, null);
      }}
    >
      {t.memories.openPhoto}
    </button>
  {/if}

  <button class="side left" aria-label={t.memories.previous} title={`${t.memories.previous} (←)`} onclick={prev}><Icon path={mdiChevronLeft} size={32} /></button>
  <button class="side right" aria-label={t.memories.next} title={`${t.memories.next} (→)`} onclick={next}><Icon path={mdiChevronRight} size={32} /></button>
</div>

<style>
  .memory {
    position: fixed;
    inset: 0;
    z-index: 90;
    background: #000;
    color: #fff;
    display: flex;
    flex-direction: column;
    outline: none;
    animation: fade 0.2s ease;
  }
  .memory :global(:focus-visible) {
    outline-color: #fff;
  }
  header {
    display: flex;
    align-items: center;
    padding: 12px 16px 8px 24px;
  }
  .years {
    font-size: 20px;
    font-weight: 600;
  }
  .date {
    font-size: 13px;
    color: rgba(255, 255, 255, 0.8);
  }
  .buttons {
    margin-left: auto;
    display: flex;
    gap: 4px;
  }
  .buttons .icon-btn:hover {
    background: rgba(255, 255, 255, 0.16);
  }
  .bars {
    display: flex;
    gap: 4px;
    padding: 0 24px 12px;
  }
  .bar {
    flex: 1;
    height: 3px;
    border-radius: 2px;
    background: rgba(255, 255, 255, 0.3);
    overflow: hidden;
  }
  .bar > div {
    height: 100%;
    background: #fff;
  }
  .stage {
    position: relative;
    flex: 1;
    min-height: 0;
    margin: 0 96px 32px;
    cursor: pointer;
  }
  .stage img,
  .stage video {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: contain;
    border-radius: 12px;
    animation: fade 0.35s ease;
  }
  .open {
    position: absolute;
    right: 24px;
    bottom: 12px;
    border: 0;
    background: transparent;
    color: rgba(255, 255, 255, 0.8);
    cursor: pointer;
    font-size: 13px;
    padding: 6px 8px;
    border-radius: 8px;
  }
  .open:hover {
    color: #fff;
    background: rgba(255, 255, 255, 0.12);
  }
  @media (prefers-reduced-motion: reduce) {
    .memory,
    .stage img,
    .stage video {
      animation: none;
    }
  }
  .side {
    position: absolute;
    top: 50%;
    transform: translateY(-50%);
    width: 56px;
    height: 56px;
    border-radius: 50%;
    border: 0;
    background: rgba(255, 255, 255, 0.1);
    color: #fff;
    display: grid;
    place-items: center;
    cursor: pointer;
  }
  .side:hover {
    background: rgba(255, 255, 255, 0.2);
  }
  .left {
    left: 24px;
  }
  .right {
    right: 24px;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
</style>
