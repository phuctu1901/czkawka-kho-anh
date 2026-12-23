<script lang="ts">
  import { mdiAlertOutline, mdiCheck, mdiFolderOpenOutline, mdiImageFilterHdr } from '@mdi/js';
  import { errorMessage } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import { pickFolder } from '../lib/folderPicker';
  import { t } from '../lib/i18n';
  import { library } from '../lib/stores/library.svelte';

  let pasted = $state('');
  let busy = $state(false);
  let error = $state<string | null>(null);

  async function start(path: string | null) {
    const p = path?.trim();
    if (!p) return;
    busy = true;
    error = null;
    try {
      await library.setRoots([p]);
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="welcome">
  <div class="box">
    <span class="logo"><Icon path={mdiImageFilterHdr} size={44} /></span>
    <h1>{t.welcome.title}</h1>
    <p class="lead">{t.welcome.body}</p>
    <ul class="facts">
      {#each t.welcome.facts as fact (fact)}
        <li><Icon path={mdiCheck} size={18} />{fact}</li>
      {/each}
    </ul>
    <button class="btn primary big" disabled={busy} onclick={async () => start(await pickFolder())}>
      <Icon path={mdiFolderOpenOutline} size={22} />{t.welcome.choose}
    </button>
    <div class="or muted">{t.welcome.orPaste}</div>
    <form
      class="paste"
      onsubmit={(e) => {
        e.preventDefault();
        void start(pasted);
      }}
    >
      <input class="input" placeholder={t.settings.pathPlaceholder} aria-label={t.settings.pastePath} bind:value={pasted} />
      <button class="btn" type="submit" disabled={busy || !pasted.trim()}>{t.welcome.start}</button>
    </form>
    {#if error}
      <div class="notice danger" role="alert">
        <Icon path={mdiAlertOutline} size={18} />
        <div class="selectable"><strong>{t.settings.rootsError}</strong><br />{error}</div>
      </div>
    {/if}
  </div>
</div>

<style>
  .welcome {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 24px;
    overflow-y: auto;
    background: var(--bg);
  }
  .box {
    max-width: 520px;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 12px;
  }
  .logo {
    width: 80px;
    height: 80px;
    border-radius: 24px;
    display: grid;
    place-items: center;
    background: var(--primary);
    color: var(--primary-fg);
    margin-bottom: 8px;
  }
  h1 {
    margin: 0;
    font-size: 28px;
    letter-spacing: -0.02em;
  }
  .lead {
    margin: 0;
    font-size: 15px;
    color: var(--fg-muted);
  }
  .facts {
    margin: 4px 0 16px;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: 6px;
    text-align: left;
    color: var(--fg-muted);
  }
  .facts li {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .facts :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--ok);
  }
  .big {
    height: 48px;
    padding: 0 28px;
    font-size: 15px;
  }
  .or {
    margin-top: 8px;
    font-size: 13px;
  }
  .paste {
    display: flex;
    gap: 8px;
    width: 100%;
  }
  .notice {
    width: 100%;
    text-align: left;
  }
  .paste .input {
    flex: 1;
  }
</style>
