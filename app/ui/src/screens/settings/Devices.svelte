<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Head from './Head.svelte';
  import { device } from '$lib/device/store.svelte';
  import { settingsStore as s } from '$lib/settings/store.svelte';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';

  /** adb, the devices it sees, and the question before cheats of an unknown key go to one. */
  const d = $derived(device.discovery);
  let looking = $state(false);

  async function look() {
    looking = true;
    await device.discover();
    looking = false;
  }

  async function chooseAdb() {
    if (!inTauri) return void toasts.show('Picking a program needs the Mistel window', 'warn');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ multiple: false, title: 'The adb program' });
    if (typeof picked === 'string') device.chooseAdb(picked);
  }

  const REACH: Record<string, string> = { ready: 'Ready', unauthorized: 'Allow this computer on the device', offline: 'Offline', 'no-permissions': 'No permission to reach it', other: 'Not ready' };
</script>

<Head title="Devices" note="Mistel reaches a device running Peanuts Native over adb, on the Test screen. It sends cheats only to the Peanuts test and developer builds, never to the build players install." />
<div class="box">
  <div class="bh"><span class="h3">The adb program</span><span class="meta push">{device.adb ? 'chosen by you' : 'found by Mistel'}</span></div>
  <div class="line">
    {#if d?.adb.path}<span class="mono">{d.adb.path}</span>
    {:else if d}<span class="st bad">Not found{d.adb.looked.length ? `. Looked in: ${d.adb.looked.join(', ')}` : ''}</span>
    {:else}<span class="note">{device.adb ?? 'Mistel looks for it on the PATH and in the Android SDK when you look for devices.'}</span>{/if}
  </div>
  <div class="bf">
    <Button onclick={chooseAdb}>Choose adb</Button>
    {#if device.adb}<Button onclick={() => device.chooseAdb(null)}>Use the one Mistel finds</Button>{/if}
    <Button onclick={look} disabled={looking}>{looking ? 'Looking' : 'Look for devices'}</Button>
  </div>
</div>
<div class="box">
  <div class="bh"><span class="h3">Devices</span><span class="meta push">{d ? `${d.devices.length} connected` : 'not looked for yet'}</span></div>
  {#each d?.devices ?? [] as x (x.serial)}
    <div class="dev" title={x.serial}>
      <span class="two"><span class="nm">{[x.maker, x.model].filter(Boolean).join(' ') || 'A device'}</span><span class="meta">{x.link === 'usb' ? 'USB' : x.link === 'network' ? 'Wi-Fi' : 'Emulator'}{x.android ? `, Android ${x.android}` : ''}</span></span>
      <span class="st {x.reach === 'ready' ? 'ok' : 'warn'}"><i class="sq {x.reach === 'ready' ? 'ok' : 'warn'}"></i>{REACH[x.reach] ?? x.state}</span>
      <span class="meta">{x.peanuts.length ? x.peanuts.map((p) => `${p.label}${p.usable ? '' : ' (not used)'}`).join(', ') : 'No Peanuts Native'}</span>
    </div>
  {:else}
    <div class="line"><span class="note">{d ? 'adb sees no device.' : 'Look for devices to see them here.'}</span></div>
  {/each}
</div>
<Checkbox bind:checked={() => s.settings.askUnknownKeys, (v) => void s.patch({ askUnknownKeys: v })}>Ask before cheats from an unknown key go to a device</Checkbox>

<style>
  .box { border: 1px solid var(--rule); border-radius: var(--radius); }
  .bh { display: flex; align-items: baseline; padding: 12px 14px; border-bottom: 1px solid var(--rule); }
  .line { padding: 10px 14px; border-bottom: 1px solid var(--rule); }
  .line .mono { font-size: 13px; overflow-wrap: anywhere; }
  .bf { display: flex; gap: 8px; padding: 10px 14px; flex-wrap: wrap; }
  .dev { display: grid; grid-template-columns: minmax(0, 1fr) auto minmax(0, 1.2fr); gap: 12px; align-items: center; padding: 10px 14px; border-bottom: 1px solid var(--rule); }
  .two { display: flex; flex-direction: column; }
  .nm { font-weight: 500; }
</style>
