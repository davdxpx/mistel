<script lang="ts">
  import { fade } from 'svelte/transition';
  import Button from '../../components/Button.svelte';
  import Field from '../../components/Field.svelte';
  import { FAST, ms } from '$lib/motion';
  import type { Gate } from '$lib/device/model';
  import { deviceName, installProgressLine } from '$lib/device/model';
  import { device } from '$lib/device/store.svelte';
  import type { Found } from '$lib/device/types';

  /** What stands between the screen and a test, with the way past it. */
  let { gate, chooseAdb, chooseSource }: { gate: Gate; chooseAdb: () => void; chooseSource: () => void } = $props();

  let address = $state('');
  let code = $state('');

  async function connect(): Promise<void> {
    const outcome = await device.connect(address.trim(), code.trim() || undefined);
    if (outcome === 'connected') {
      address = '';
      code = '';
    } else if (outcome === 'paired') {
      code = '';
    }
  }

  function use(f: Found): void {
    address = f.address;
    if (!f.pairing) void device.connect(f.address);
  }

  const installing = $derived(device.busy === 'install-adb' && device.installProgress !== null);
  const progress = $derived(device.installProgress ? installProgressLine(device.installProgress) : null);
</script>

<div class="gate" in:fade={{ duration: ms(FAST) }}>
  {#if gate.kind === 'no-adb'}
    <h2 class="h2">adb was not found</h2>
    <p class="note">Mistel talks to devices through adb, Android's platform tools. Install them directly from Google, or choose the adb program you already have.</p>
    <div class="acts">
      <Button variant="pri" disabled={device.busy !== null} onclick={() => void device.installAdb()}>Install adb (Android Platform Tools)</Button>
      <Button disabled={device.busy !== null} onclick={chooseAdb}>Choose adb</Button>
      <Button disabled={device.busy !== null} onclick={() => void device.discover()}>Look again</Button>
    </div>
    {#if installing && progress}
      <div class="prog">
        <div class="pbar"><div class="pfill" class:indet={progress.pct === null} style:width={progress.pct !== null ? `${progress.pct}%` : '35%'}></div></div>
        <span class="meta">{progress.text}</span>
        <Button onclick={() => void device.cancelInstallAdb()}>Cancel</Button>
      </div>
    {/if}
    {#if gate.looked.length}
      <p class="meta">Looked in:</p>
      <ul class="code looked">{#each gate.looked as p (p)}<li>{p}</li>{/each}</ul>
    {/if}
  {:else if gate.kind === 'adb-error'}
    <h2 class="h2">adb does not answer</h2>
    <p class="code">{gate.message}</p>
    <div class="acts">
      <Button variant="pri" disabled={device.busy !== null} onclick={() => void device.restartAdb()}>{device.busy === 'restart-adb' ? 'Restarting' : 'Restart adb server'}</Button>
      <Button disabled={device.busy !== null} onclick={() => void device.installAdb()}>Install adb</Button>
      <Button disabled={device.busy !== null} onclick={() => void device.discover()}>Try again</Button>
      <Button disabled={device.busy !== null} onclick={chooseAdb}>Choose another adb</Button>
    </div>
    {#if installing && progress}
      <div class="prog">
        <div class="pbar"><div class="pfill" class:indet={progress.pct === null} style:width={progress.pct !== null ? `${progress.pct}%` : '35%'}></div></div>
        <span class="meta">{progress.text}</span>
        <Button onclick={() => void device.cancelInstallAdb()}>Cancel</Button>
      </div>
    {/if}
  {:else if gate.kind === 'no-device'}
    <h2 class="h2">No device connected</h2>
    <p class="note">Connect your device by USB or over Wi-Fi using Wireless debugging.</p>
    <div class="check">
      <span class="h3">USB setup checklist</span>
      <ol class="steps">
        <li>Turn on Developer options and enable USB debugging on the device.</li>
        <li>Set the USB mode to File Transfer (MTP) if the computer does not detect the device.</li>
        <li>Accept the "Allow USB debugging" prompt on the device screen.</li>
      </ol>
      <p class="note">For Wireless debugging (Android 11 and later): pair once using the 6-digit code and pairing port under Pair device with pairing code, then connect to the main Wireless debugging IP address and port.</p>
    </div>
  {:else if gate.kind === 'unauthorized'}
    <h2 class="h2">{deviceName(gate.device)} waits for you</h2>
    <p class="note">Allow USB debugging from this computer on the device's screen. If it asks nothing, unplug and plug it in again.</p>
    <div class="acts">
      <Button disabled={device.busy !== null} onclick={() => void device.reconnectOffline()}>{device.busy === 'reconnect' ? 'Reconnecting' : 'Reconnect offline'}</Button>
      <Button disabled={device.busy !== null} onclick={() => void device.restartAdb()}>{device.busy === 'restart-adb' ? 'Restarting' : 'Restart adb server'}</Button>
    </div>
  {:else if gate.kind === 'offline'}
    <h2 class="h2">{deviceName(gate.device)} is offline</h2>
    <p class="note">adb knows it but it does not answer. Unplug and plug it in again, or ask adb to reconnect offline devices.</p>
    <div class="acts">
      <Button variant="pri" disabled={device.busy !== null} onclick={() => void device.reconnectOffline()}>{device.busy === 'reconnect' ? 'Reconnecting' : 'Reconnect offline'}</Button>
      <Button disabled={device.busy !== null} onclick={() => void device.restartAdb()}>{device.busy === 'restart-adb' ? 'Restarting' : 'Restart adb server'}</Button>
    </div>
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
    <h2 class="h2">{gate.app.label} {gate.app.version ?? ''} is not a build Mistel works with</h2>
    <p class="note">Mistel sends commands and files only to the Peanuts Native test or developer build. Install the test build beside it; your other builds are left as they are.</p>
  {:else if gate.kind === 'no-source'}
    <h2 class="h2">Choose what to test</h2>
    <p class="note">Open a cheat file in the editor, or choose a cheat file or a pack.</p>
    <div class="acts"><Button variant="pri" onclick={chooseSource}>Choose a cheat file or pack</Button></div>
  {/if}

  {#if gate.kind === 'no-device' || gate.kind === 'offline' || device.connectOpen}
    <div class="net">
      <span class="h3">Over the network</span>
      {#if device.pairedHint}<p class="hint">{device.pairedHint}</p>{/if}
      <div class="form">
        <Field label="Address" placeholder="host:port" mono bind:value={address} />
        <Field label="Pairing code (once, Android 11 and later)" placeholder="six digits" mono bind:value={code} />
        <Button variant="pri" disabled={!address.trim() || device.busy !== null} onclick={() => void connect()}>{code.trim() ? 'Pair and connect' : 'Connect'}</Button>
      </div>
      {#if gate.kind === 'no-device' && gate.found.length}
        <p class="meta">Found on the network:</p>
        {#each gate.found as f (f.address + f.pairing)}
          <div class="found">
            <span class="mono">{f.address}</span><span class="meta">{f.name}{f.pairing ? ', waits for its pairing code' : ''}</span>
            <Button disabled={device.busy !== null} onclick={() => use(f)}>{f.pairing ? 'Use this address' : 'Connect'}</Button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  .gate { padding: 28px 24px; display: flex; flex-direction: column; gap: 12px; max-width: 720px; }
  .acts { display: flex; gap: 8px; flex-wrap: wrap; }
  .looked { list-style: none; white-space: normal; }
  .prog { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 10px; align-items: center; padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--wash); }
  .pbar { height: 6px; border-radius: 3px; background: var(--rule2); overflow: hidden; }
  .pfill { height: 100%; background: var(--ink); transition: width var(--t-fast) var(--ease); }
  .check { padding: 12px 14px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--wash); display: flex; flex-direction: column; gap: 8px; }
  .check .note { margin: 0; }
  .steps { margin: 0; padding-left: 18px; font-size: 13px; color: var(--ink2); line-height: 1.6; }
  .hint { margin: 0; padding: 8px 10px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--sel); font-size: 13px; color: var(--ink); }
  .net { margin-top: 12px; padding-top: 16px; border-top: 1px solid var(--rule); display: flex; flex-direction: column; gap: 10px; }
  .form { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto; gap: 12px; align-items: end; }
  .found { display: grid; grid-template-columns: auto minmax(0, 1fr) auto; gap: 12px; align-items: center; }
</style>
