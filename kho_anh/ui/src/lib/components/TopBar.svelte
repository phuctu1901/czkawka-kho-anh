<script lang="ts">
  import {
    mdiClose,
    mdiCogOutline,
    mdiImageFilterHdr,
    mdiKeyboardOutline,
    mdiMagnify,
    mdiWeatherNight,
    mdiWeatherSunny,
  } from '@mdi/js';
  import { t } from '../i18n';
  import { dialogs } from '../stores/dialogs.svelte';
  import { href, router } from '../stores/router.svelte';
  import { selection } from '../stores/selection.svelte';
  import { theme } from '../stores/theme.svelte';
  import { viewer } from '../stores/viewer.svelte';
  import { isTyping } from '../utils/focus';
  import Icon from './Icon.svelte';
  import SelectionBar from './SelectionBar.svelte';

  let query = $state('');
  let input: HTMLInputElement | undefined = $state();

  $effect(() => {
    if (router.section === 'search') query = router.query.get('q') ?? '';
  });

  function submit(e: SubmitEvent) {
    e.preventDefault();
    const q = query.trim();
    if (q) router.navigate(`/search?q=${encodeURIComponent(q)}`);
  }

  function clear() {
    query = '';
    if (router.section === 'search') router.navigate('/explore');
    input?.focus();
  }

  /** App-wide shortcuts: "/" jumps to search, "?" lists the shortcuts. */
  function onKeydown(e: KeyboardEvent) {
    if (e.metaKey || e.ctrlKey || e.altKey || isTyping(e.target) || dialogs.anyOpen) return;
    if (e.key === '?') {
      e.preventDefault();
      dialogs.shortcutsOpen = true;
    } else if (e.key === '/' && !viewer.asset && input) {
      e.preventDefault();
      input.focus();
      input.select();
    }
  }
</script>

<svelte:window onkeydown={onKeydown} />

<header class="topbar">
  {#if selection.size > 0}
    <SelectionBar />
  {:else}
    <a class="brand" href={href('/photos')}>
      <span class="logo"><Icon path={mdiImageFilterHdr} size={22} /></span>
      <span>{t.appName}</span>
    </a>
    <form class="search" role="search" onsubmit={submit}>
      <Icon path={mdiMagnify} size={22} />
      <input
        type="search"
        placeholder={t.topbar.searchPlaceholder}
        aria-label={t.topbar.searchLabel}
        title={`${t.topbar.searchLabel} (/)`}
        bind:this={input}
        bind:value={query}
        onkeydown={(e) => e.key === 'Escape' && (e.currentTarget as HTMLInputElement).blur()}
      />
      {#if query}
        <button type="button" class="icon-btn small" aria-label={t.topbar.clearSearch} onclick={clear}>
          <Icon path={mdiClose} size={18} />
        </button>
      {/if}
    </form>
    <div class="right">
      <button
        class="icon-btn"
        title={`${t.topbar.shortcuts} (?)`}
        aria-label={t.topbar.shortcuts}
        onclick={() => (dialogs.shortcutsOpen = true)}
      >
        <Icon path={mdiKeyboardOutline} />
      </button>
      <button class="icon-btn" title={t.topbar.themeToggle} aria-label={t.topbar.themeToggle} onclick={() => theme.toggle()}>
        <Icon path={theme.dark ? mdiWeatherSunny : mdiWeatherNight} />
      </button>
      <a class="icon-btn" href={href('/settings')} title={t.nav.settings} aria-label={t.nav.settings}>
        <Icon path={mdiCogOutline} />
      </a>
    </div>
  {/if}
</header>

<style>
  .topbar {
    height: var(--topbar-h);
    flex: none;
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 0 16px 0 0;
    border-bottom: 1px solid var(--border);
    background: var(--bg);
    position: relative;
    z-index: 20;
  }
  .brand {
    width: var(--sidebar-w);
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding-left: 24px;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.02em;
    color: var(--primary);
  }
  .brand:focus-visible {
    outline-offset: -4px;
    border-radius: 12px;
  }
  .logo {
    width: 34px;
    height: 34px;
    border-radius: 10px;
    background: var(--primary);
    color: var(--primary-fg);
    display: grid;
    place-items: center;
  }
  .search {
    flex: 1;
    max-width: 720px;
    height: 48px;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 8px 0 18px;
    border-radius: 999px;
    background: var(--bg-muted);
    color: var(--fg-muted);
    border: 1px solid transparent;
  }
  .search:focus-within {
    background: var(--bg-elevated);
    border-color: var(--primary);
    box-shadow: var(--shadow);
  }
  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--fg);
    font-size: 15px;
  }
  .search input::-webkit-search-cancel-button {
    display: none;
  }
  .icon-btn.small {
    width: 32px;
    height: 32px;
  }
  .right {
    margin-left: auto;
    display: flex;
    gap: 4px;
  }
</style>
