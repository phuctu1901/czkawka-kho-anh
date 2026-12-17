<script lang="ts">
  import { mdiFolderOpenOutline, mdiImageFilterHdr } from '@mdi/js';
  import { errorMessage } from '../lib/api';
  import Icon from '../lib/components/Icon.svelte';
  import { pickFolder } from '../lib/folderPicker';
  import { t } from '../lib/i18n';
  import { library } from '../lib/stores/library.svelte';
  import { toasts } from '../lib/stores/toasts.svelte';

  let pasted = $state('');
  let busy = $state(false);

  async function start(path: string | null) {
    const p = path?.trim();
    if (!p) return;
    busy = true;
    try {
      await library.setRoots([p]);
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busy = false;
    }
  }
</script>

<div class="welcome">
  <div class="box">
    <span class="logo"><Icon path={mdiImageFilterHdr} size={44} /></span>
    <h1>{t.welcome.title}</h1>
    <p class="muted">{t.welcome.body}</p>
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
  </div>
</div>

<style>
  .welcome {
    height: 100%;
    display: grid;
    place-items: center;
    padding: 24px;
    background:
      radial-gradient(circle at 20% 10%, var(--primary-soft), transparent 45%),
      radial-gradient(circle at 80% 90%, var(--primary-soft), transparent 40%),
      var(--bg);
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
  p {
    margin: 0 0 12px;
    font-size: 15px;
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
  .paste .input {
    flex: 1;
  }
</style>
