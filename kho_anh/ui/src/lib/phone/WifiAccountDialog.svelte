<script lang="ts">
  import { errorMessage } from '../api';
  import Modal from '../components/Modal.svelte';
  import { t } from '../i18n';
  import { toasts } from '../stores/toasts.svelte';
  import { wifi } from '../stores/wifi.svelte';

  let { onclose }: { onclose: () => void } = $props();

  const MIN_PASSWORD = 8;
  const changing = !!wifi.status?.ownerEmail;
  let email = $state(wifi.status?.ownerEmail ?? '');
  let password = $state('');
  let show = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);

  const valid = $derived(email.trim().includes('@') && password.length >= MIN_PASSWORD);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!valid || busy) return;
    busy = true;
    error = null;
    try {
      await wifi.setOwner(email.trim(), password);
      toasts.show(changing ? `${t.wifi.accountSaved}. ${t.wifi.passwordKept}` : t.wifi.accountSaved);
      onclose();
    } catch (err) {
      error = errorMessage(err);
    } finally {
      busy = false;
    }
  }
</script>

<Modal title={t.wifi.accountTitle} {onclose}>
  <form id="wifi-account" class="fields" onsubmit={save}>
    <p class="muted small">{t.wifi.accountBody}</p>
    <label>
      <span>{t.wifi.email}</span>
      <input
        class="input"
        type="email"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        bind:value={email}
        data-autofocus
      />
      <span class="hint">{t.wifi.emailHint}</span>
    </label>
    <label>
      <span>{t.wifi.password}</span>
      <input
        class="input"
        type={show ? 'text' : 'password'}
        autocomplete="new-password"
        autocapitalize="off"
        spellcheck="false"
        aria-invalid={password.length > 0 && password.length < MIN_PASSWORD}
        bind:value={password}
      />
      <span class="hint">{t.wifi.passwordHint}</span>
    </label>
    <label class="check"><input type="checkbox" bind:checked={show} />{t.wifi.showPassword}</label>
    {#if error}<div class="notice danger selectable" role="alert">{error}</div>{/if}
  </form>
  {#snippet actions()}
    <button class="btn ghost" type="button" onclick={onclose}>{t.common.cancel}</button>
    <button class="btn primary" type="submit" form="wifi-account" disabled={!valid || busy}>{t.wifi.saveAccount}</button>
  {/snippet}
</Modal>

<style>
  .fields {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .fields p {
    margin: 0;
  }
  .fields label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    font-weight: 600;
  }
  .hint {
    font-weight: 400;
    color: var(--fg-muted);
  }
  .fields label.check {
    flex-direction: row;
    align-items: center;
    gap: 8px;
    font-weight: 400;
    font-size: 14px;
  }
</style>
