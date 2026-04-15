<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import type { AppConfig } from '$lib/types';
  export let config: AppConfig;
  let host = config.backend.ntfy.host;
  let topic = config.backend.ntfy.topic;
  let maxAttachmentSizeMb: number = config.backend.max_attachment_size_mb ?? 15;
  let token = '';
  let tokenSet = config.has_ntfy_token ?? false;
  let tokenEdited = false;
  let error = ''; let saved = false; let testing = false; let testResult = '';

  async function save() {
    error = '';
    try {
      const invokeArgs: any = { host, topic, maxAttachmentSizeMb };
      if (tokenEdited) { invokeArgs.token = token !== '' ? token : null; }
      await invoke('save_backend', invokeArgs);
      // Read tokenEdited before resetting it; token is not cleared (host/topic parity).
      tokenSet = token !== '' ? true : (tokenEdited ? false : tokenSet);
      tokenEdited = false;
      saved = true; setTimeout(() => saved = false, 2000);
    } catch (e: any) { error = String(e); }
  }
  async function generate() { topic = await invoke('cmd_generate_topic'); }
  async function testConn() {
    testing = true; testResult = '';
    try { await invoke('test_connection', { host, topic, token: token || null }); testResult = '✓ Connected'; }
    catch (e: any) { testResult = `✗ ${e}`; }
    testing = false;
  }
</script>

<section>
  <h2>Backend</h2>
  <label>ntfy host<input type="text" bind:value={host} placeholder="https://ntfy.sh" /></label>
  <label>Topic
    <div class="row">
      <input type="text" bind:value={topic} placeholder="clipshift-..." />
      <button class="sec" on:click={generate}>Generate</button>
    </div>
  </label>
  <label>Bearer token (optional)<input type="password" bind:value={token} on:input={() => tokenEdited = true} placeholder={tokenSet && !token ? '••••••••' : ''} /></label>
  <label>Max attachment size (MB)<input type="number" bind:value={maxAttachmentSizeMb} min="1" step="1" /></label>
  {#if error}<p class="error">{error}</p>{/if}
  <div class="actions">
    <button on:click={save}>Save</button>
    {#if saved}<span class="ok">Saved</span>{/if}
    <button class="sec" on:click={testConn} disabled={testing}>{testing ? 'Testing…' : 'Test Connection'}</button>
    {#if testResult}<span class:ok={testResult.startsWith('✓')} class:error={!testResult.startsWith('✓')}>{testResult}</span>{/if}
  </div>
</section>

<style>
  section { margin-bottom:1.5rem; padding:1rem; border:1px solid #e2e8f0; border-radius:8px; }
  h2 { margin:0 0 1rem; font-size:1rem; font-weight:600; }
  label { display:block; margin-bottom:.5rem; }
  input[type="text"],input[type="password"],input[type="number"] { display:block; width:100%; margin-top:.25rem; padding:.4rem; border:1px solid #cbd5e0; border-radius:4px; box-sizing:border-box; }
  .row { display:flex; gap:.5rem; } .row input { flex:1; }
  .actions { display:flex; gap:.75rem; align-items:center; margin-top:.75rem; flex-wrap:wrap; }
  button { padding:.4rem 1rem; background:#3182ce; color:#fff; border:none; border-radius:4px; cursor:pointer; }
  button.sec { background:#e2e8f0; color:#2d3748; }
  button:disabled { opacity:.5; cursor:default; }
  .ok { color:#38a169; font-size:.875rem; }
  .error { color:#e53e3e; font-size:.875rem; }
</style>
