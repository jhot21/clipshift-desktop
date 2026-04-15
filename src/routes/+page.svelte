<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { AppConfig } from '$lib/types';
  import GeneralSettings from '$lib/components/GeneralSettings.svelte';
  import BackendSettings from '$lib/components/BackendSettings.svelte';
  import EncryptionSettings from '$lib/components/EncryptionSettings.svelte';

  let config: AppConfig | null = null;
  let bannerDismissed = false;
  $: isFirstRun = config && !config?.backend?.ntfy?.topic;

  onMount(async () => { config = await invoke('get_config'); });
</script>

<main>
  {#if isFirstRun && !bannerDismissed}
    <div class="banner">
      Welcome to ClipSHIFT — set your topic to get started.
      <button on:click={() => bannerDismissed = true}>✕</button>
    </div>
  {/if}
  {#if config}
    <GeneralSettings {config} />
    <BackendSettings {config} />
    <EncryptionSettings {config} />
  {:else}
    <p>Loading…</p>
  {/if}
</main>

<style>
  main { padding: 1rem; font-family: system-ui, sans-serif; max-width: 440px; }
  .banner { background: #e8f4fd; border: 1px solid #bee3f8; border-radius: 6px;
    padding: .75rem 1rem; margin-bottom: 1rem; display: flex; justify-content: space-between; }
  .banner button { background: none; border: none; cursor: pointer; }
</style>
