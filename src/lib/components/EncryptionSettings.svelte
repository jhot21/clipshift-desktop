<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import type { AppConfig } from '$lib/types';
  export let config: AppConfig;
  let enabled = config.crypto.enabled;
  let passphraseSet = config.has_passphrase ?? false;
  let passphrase = ''; let confirm = '';
  let error = ''; let saved = false;

  async function save() {
    error = '';
    const keepPassphrase = enabled && passphraseSet && !passphrase;
    if (enabled && !keepPassphrase) {
      if (!passphrase) { error = 'Passphrase is required'; return; }
      if (passphrase !== confirm) { error = 'Passphrases do not match'; return; }
    }
    try {
      await invoke('save_encryption', { enabled, passphrase: enabled && !keepPassphrase ? passphrase : null, keepPassphrase });
      // Read passphraseSet before clearing passphrase: !!passphrase is true when user just set a new one.
      passphraseSet = enabled && (!!passphrase || passphraseSet);
      saved = true; passphrase = ''; confirm = '';
      setTimeout(() => saved = false, 2000);
    } catch (e: any) { error = String(e); }
  }
</script>

<section>
  <h2>Encryption</h2>
  <label><input type="checkbox" bind:checked={enabled} /> Enable end-to-end encryption</label>
  {#if enabled}
    <label>Passphrase<input type="password" bind:value={passphrase} autocomplete="new-password" /></label>
    <label>Confirm passphrase<input type="password" bind:value={confirm} autocomplete="new-password" /></label>
    <p class="note">Your passphrase is stored in your system keychain and never written to disk.</p>
    {#if passphraseSet && !passphrase}
      <p class="note">Passphrase saved in keychain — enter a new one to change it</p>
    {/if}
  {/if}
  {#if error}<p class="error">{error}</p>{/if}
  <button on:click={save}>Save</button>
  {#if saved}<span class="ok">Saved</span>{/if}
</section>

<style>
  section { margin-bottom:1.5rem; padding:1rem; border:1px solid #e2e8f0; border-radius:8px; }
  h2 { margin:0 0 1rem; font-size:1rem; font-weight:600; }
  label { display:block; margin-bottom:.5rem; }
  input[type="password"] { display:block; width:100%; margin-top:.25rem; padding:.4rem; border:1px solid #cbd5e0; border-radius:4px; box-sizing:border-box; }
  .note { font-size:.8rem; color:#718096; margin:.25rem 0 0; }
  button { margin-top:.75rem; padding:.4rem 1rem; background:#3182ce; color:#fff; border:none; border-radius:4px; cursor:pointer; }
  .error { color:#e53e3e; font-size:.875rem; }
  .ok { color:#38a169; margin-left:.5rem; font-size:.875rem; }
</style>
