<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { fraction, updateText, type UpdateInfo } from './lib/updates';

  let version = $state('');
  let prereleases = $state(false);
  let info = $state<UpdateInfo | null>(null);
  let checking = $state(false);
  let installing = $state(false);
  let progress = $state<number | undefined>(undefined);
  let error = $state('');

  async function check() {
    if (checking || installing) return;
    checking = true;
    error = '';
    try {
      info = await invoke<UpdateInfo>('update_check');
    } catch (e) {
      info = null;
      error = String(e);
    } finally {
      checking = false;
    }
  }

  async function install() {
    installing = true;
    progress = undefined;
    error = '';
    try {
      await invoke('update_install');
    } catch (e) {
      error = String(e);
      installing = false;
    }
  }

  async function setChannel(event: Event) {
    const box = event.currentTarget as HTMLInputElement;
    error = '';
    try {
      await invoke('settings_set_prereleases', { enabled: box.checked });
      prereleases = box.checked;
      info = null;
      await check();
    } catch (e) {
      box.checked = prereleases;
      error = String(e);
    }
  }

  function open(link: 'source' | 'license' | 'releases') {
    invoke('open_link', { link }).catch((e) => (error = String(e)));
  }

  onMount(() => {
    const listeners = [
      listen('update:check', check),
      listen<UpdateInfo>('update:found', (e) => (info = e.payload)),
      listen<{ done: number; total: number | null }>('update:progress', (e) => {
        progress = fraction(e.payload.done, e.payload.total);
      }),
    ];
    invoke<string>('app_version').then((v) => (version = v));
    invoke<{ prereleases: boolean }>('settings_get').then((s) => (prereleases = s.prereleases));
    invoke<UpdateInfo | null>('update_status').then((found) => (info ??= found));
    return () => listeners.forEach((l) => l.then((unlisten) => unlisten()));
  });
</script>

<main>
  <h1>IronDrive</h1>
  <div class="muted">{version ? `Version ${version}` : ''}</div>
  <p>Desktop client for IronDrive.</p>
  <p class="muted">This is an early version: the drive itself isn't available yet.</p>

  <h2>Updates</h2>
  <label>
    <input type="checkbox" checked={prereleases} onchange={setChannel} disabled={installing} />
    Get pre-release versions
  </label>
  <p aria-live="polite">{updateText(info, checking)}</p>
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
  {#if installing}
    <progress value={progress}></progress>
  {:else if info?.version && info.can_install}
    <button onclick={install}>Update and restart</button>
  {:else}
    <button onclick={check} disabled={checking}>Check for updates</button>
  {/if}

  <nav>
    <button class="link" onclick={() => open('releases')}>Releases</button>
    <button class="link" onclick={() => open('source')}>Source code</button>
    <button class="link" onclick={() => open('license')}>Licence (AGPL-3.0)</button>
  </nav>
</main>
