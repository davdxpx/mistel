<script lang="ts">
  import { fade } from 'svelte/transition';
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import { FAST, ms } from '$lib/motion';
  import type { Gate } from '$lib/device/model';
  import { deviceName } from '$lib/device/model';
  import { device } from '$lib/device/store.svelte';
  import type { Found } from '$lib/device/types';

  /** What stands between the screen and a test, with the way past it. */
  let { gate, chooseAdb, chooseSource }: { gate: Gate; chooseAdb: () => void; chooseSource: () => void } = $props();

  let address = $state('');
  let code = $state('');

  async function connect(): Promise<void> {
    if (await device.connect(address.trim(), code.trim() || undefined)) code = '';
  }

  function use(f: Found): void {
    address = f.address;
    if (!f.pairing) void device.connect(f.address);
  }
</script>

<div class="gate" in:fade={{ duration: ms(FAST) }}>
  {#if gate.kind === 'no-adb'}
    <h2 class="h2">adb was not found</h2>
    <p class="note">Mistel talks to devices through adb, Android's platform tools. Install them, or choose the adb program you have.</p>
    <div class="acts"><Button variant="pri" onclick={chooseAdb}>Choose adb</Button><Button onclick={() => void device.discover()}>Look again</Button></div>
    {#if gate.looked.length}
      <p class="meta">Looked in:</p>
      <ul class="code looked">{#each gate.looked as p (p)}<li>{p}</li>{/each}</ul>
    {/if}
  {:else if gate.kind === 'adb-error'}
    <h2 class="h2">adb does not answer</h2>
    <p class="code">{gate.message}</p>
    <div class="acts"><Button onclick={() => void device.discover()}>Try again</Button><Button onclick={chooseAdb}>Choose another adb</Button></div>
  {:else if gate.kind === 'no-device'}
    <h2 class="h2">No device connected</h2>
    <p class="note">Connect it by USB with USB debugging on (Settings › Developer options), or over the network: turn on Wireless debugging on the device and connect to the address it shows.</p>
  {:else if gate.kind === 'unauthorized'}
    <h2 class="h2">{deviceName(gate.device)} waits for you</h2>
    <p class="note">Allow USB debugging from this computer on the device's screen. If it asks nothing, unplug and plug it in again.</p>
  {:else if gate.kind === 'offline'}
    <h2 class="h2">{deviceName(gate.device)} is offline</h2>
    <p class="note">adb knows it but it does not answer. Unplug and plug it in again; over the network, connect again.</p>
  {:else if gate.kind === 'no-permissions'}
    <h2 class="h2">{gate.device.serial} cannot be opened</h2>
    <p class="note">Linux does not let adb open this USB device. Add a udev rule for it, or start adb as a member of the plugdev group.</p>
    <p class="code">{gate.device.state}</p>
  {:else if gate.kind === 'other-state'}
    <h2 class="h2">{deviceName(gate.device)} is in {gate.device.state}</h2>
    <p class="note">Start Android on it to test cheats.</p>
  {:else if gate.kind === 'not-answering'}
    <h2 class="h2">{deviceName(gate.device)} does not answer</h2>
    <p class="code">{gate.device.problem}</p>
  {:else if gate.kind === 'no-peanuts'}
    <h2 class="h2">No Peanuts Native on {deviceName(gate.device)}</h2>
    <p class="note">Install a Peanuts Native test or developer build on the device: Mistel puts the cheats into its folders.</p>
  {:else if gate.kind === 'release-only'}
    <h2 class="h2">{gate.app.label} {gate.app.version ?? ''} cannot take files from a computer</h2>
    <p class="note">Android lets a computer write into an app's folders only in a test or developer build. Install the Peanuts Native test build beside it; your release build is left as it is.</p>
  {:else if gate.kind === 'no-source'}
    <h2 class="h2">Choose what to test</h2>
    <p class="note">Open a cheat file in the editor, or choose a cheat file or a pack.</p>
    <div class="acts"><Button variant="pri" onclick={chooseSource}>Choose a cheat file or pack</Button></div>
  {/if}

  {#if gate.kind === 'no-device' || gate.kind === 'offline' || device.connectOpen}
    <div class="net">
      <span class="h3">Over the network</span>
      <div class="form">
        <Field label="Address" placeholder="192.0.2.20:37155" mono bind:value={address} />
        <Field label="Pairing code (once, Android 11 and later)" placeholder="six digits" mono bind:value={code} />
        <Button variant="pri" disabled={!address.trim() || device.busy === 'connect'} onclick={() => void connect()}>{code.trim() ? 'Pair and connect' : 'Connect'}</Button>
      </div>
      {#if gate.kind === 'no-device' && gate.found.length}
        <p class="meta">Found on the network:</p>
        {#each gate.found as f (f.address + f.pairing)}
          <div class="found">
            <span class="mono">{f.address}</span><span class="meta">{f.name}{f.pairing ? ', waits for its pairing code' : ''}</span>
            <Button onclick={() => use(f)}>{f.pairing ? 'Use this address' : 'Connect'}</Button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  .gate { padding: 28px 24px; display: flex; flex-direction: column; gap: 12px; max-width: 720px; }
  .acts { display: flex; gap: 8px; }
  .looked { list-style: none; white-space: normal; }
  .net { margin-top: 12px; padding-top: 16px; border-top: 1px solid var(--rule); display: flex; flex-direction: column; gap: 10px; }
  .form { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto; gap: 12px; align-items: end; }
  .found { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: 12px; align-items: center; }
</style>
