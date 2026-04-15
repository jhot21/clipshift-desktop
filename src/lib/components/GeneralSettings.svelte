<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import type { AppConfig } from '$lib/types';
  export let config: AppConfig;
  let deviceName = config.device_name;
  let notificationsEnabled = config.notifications_enabled;
  let launchAtLogin = config.launch_at_login ?? false;
  let error = ''; let saved = false;

  async function save() {
    error = '';
    try {
      await invoke('save_general', { deviceName, notificationsEnabled, launchAtLogin });
      saved = true; setTimeout(() => saved = false, 2000);
    } catch (e: any) { error = String(e); }
  }
</script>

<section>
  <h2>General</h2>
  <label>Device name<input type="text" bind:value={deviceName} /></label>
  <label><input type="checkbox" bind:checked={launchAtLogin} /> Launch at login</label>
  <label><input type="checkbox" bind:checked={notificationsEnabled} /> Show notifications</label>
  {#if error}<p class="error">{error}</p>{/if}
  <button on:click={save}>Save</button>
  {#if saved}<span class="ok">Saved</span>{/if}
</section>

<style>
  section { margin-bottom:1.5rem; padding:1rem; border:1px solid #e2e8f0; border-radius:8px; }
  h2 { margin:0 0 1rem; font-size:1rem; font-weight:600; }
  label { display:block; margin-bottom:.5rem; }
  input[type="text"] { display:block; width:100%; margin-top:.25rem; padding:.4rem; border:1px solid #cbd5e0; border-radius:4px; box-sizing:border-box; }
  button { margin-top:.75rem; padding:.4rem 1rem; background:#3182ce; color:#fff; border:none; border-radius:4px; cursor:pointer; }
  .error { color:#e53e3e; font-size:.875rem; }
  .ok { color:#38a169; margin-left:.5rem; font-size:.875rem; }
</style>
