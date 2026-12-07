<script lang="ts">
  import { slide } from 'svelte/transition';
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import Head from './Head.svelte';
  import { copyText } from '$lib/clipboard';
  import { baseName } from '$lib/library/model';
  import { library } from '$lib/library/store.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import { backupName, handover, keyLabel, keyState, passphraseProblem, shortId, signsWords } from '$lib/settings/model';
  import { settingsStore as s } from '$lib/settings/store.svelte';
  import type { Trusted } from '$lib/settings/api';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';

  /** The player's signing keys in the keychain, a hand-over to a new key, and the authors they trust. */

  const COLS = '1.1fr 1.3fr 110px 1.2fr 190px';
  let sel = $state<string | null>(null);
  const keys = $derived(s.keys);
  const cur = $derived(keys.find((k) => k.key_id === sel) ?? [...keys].reverse().find((k) => k.state === 'active') ?? keys[0] ?? null);
  const ho = $derived(handover(keys, library.index));
  const noKeychain = $derived(s.keychain !== null && !s.keychain.ok);

  type Panel = 'new' | 'rotate' | 'backup' | 'restore' | 'trust' | null;
  let panel = $state<Panel>(null);
  let name = $state('');
  let pass = $state('');
  let again = $state('');
  let restoreFrom = $state<string | null>(null);
  let trustText = $state('');
  let trustName = $state('');
  let trustFile = $state<string | null>(null);
  let trustSeen = $state<Trusted | string | null>(null);

  function show(p: Panel) {
    panel = panel === p ? null : p;
    pass = again = '';
    // "Mine 2027" hands over to "Mine 2028": a year at the end of the name moves on, else one is added
    name = p === 'rotate' && cur ? `${cur.name.replace(/\s+\d{4}$/, '')} ${Math.max(new Date().getFullYear(), Number(cur.name.match(/(\d{4})$/)?.[1] ?? 0)) + 1}` : '';
  }

  async function dialogs() {
    if (!inTauri) {
      toasts.show('This needs the Mistel window', 'warn');
      return null;
    }
    return import('@tauri-apps/plugin-dialog');
  }

  async function create() {
    if (await s.create(name)) panel = null;
  }

  async function rotate() {
    if (!cur) return;
    const k = await s.rotate(cur.key_id, name);
    if (k) {
      panel = null;
      sel = k.key_id;
    }
  }

  async function copyPublic() {
    if (!cur) return;
    try {
      const ok = await copyText(await s.publicText(cur.key_id));
      toasts.show(ok ? `Copied the public key of ${cur.name}: give it to anyone who checks your files` : 'The clipboard did not take it', ok ? 'ok' : 'bad');
    } catch (e) {
      toasts.show(String((e as { message?: string })?.message ?? e), 'bad');
    }
  }

  async function savePublic() {
    if (!cur) return;
    const d = await dialogs();
    const to = await d?.save({ title: 'Save the public key', defaultPath: backupName(cur.name, 'pub'), filters: [{ name: 'Public keys', extensions: ['pub'] }] });
    if (to) await s.savePublic(cur.key_id, to);
  }

  async function backup() {
    if (!cur || passphraseProblem(pass, again)) return;
    const d = await dialogs();
    const to = await d?.save({ title: `An encrypted backup of ${cur.name}`, defaultPath: backupName(cur.name, 'mistel-key'), filters: [{ name: 'Key backups', extensions: ['mistel-key'] }] });
    if (!to) return;
    if (await s.backup(cur.key_id, pass, to)) {
      panel = null;
      pass = again = '';
    }
  }

  async function pickRestore() {
    const d = await dialogs();
    const picked = await d?.open({ multiple: false, title: 'A key backup', filters: [{ name: 'Key backups', extensions: ['mistel-key', 'toml', 'txt'] }] });
    if (typeof picked !== 'string') return;
    restoreFrom = picked;
    show('restore');
  }

  async function restore() {
    if (!restoreFrom) return;
    const k = await s.restore(restoreFrom, pass);
    if (k) {
      panel = null;
      pass = '';
      sel = k.key_id;
    }
  }

  async function importKey() {
    const d = await dialogs();
    const picked = await d?.open({ multiple: false, title: 'A secret key file of mistel keygen', filters: [{ name: 'Key files', extensions: ['key', 'toml'] }] });
    if (typeof picked !== 'string') return;
    const k = await s.importKey(picked);
    if (k) sel = k.key_id;
  }

  async function ask(text: string, title: string, ok: string): Promise<boolean> {
    const d = await dialogs();
    const r = await d?.message(text, { title, kind: 'warning', buttons: { ok, cancel: 'Cancel' } });
    return r === ok || r === 'Ok' || r === 'Yes';
  }

  async function revoke() {
    if (!cur) return;
    const handing = keys.find((k) => k.state === 'handing-over' && k.next === cur.key_id);
    const text =
      `Revoke ${cur.name}? It signs nothing from now on, and it is named as revoked in your trust list. ` +
      'Runtimes that learn its key id refuse every file signed only with it, also versions players have now. ' +
      (handing ? `${handing.name} stops handing over to it and signs alone again. ` : '') +
      'This cannot be taken back.';
    if (await ask(text, 'Revoke a key', `Revoke ${cur.name}`)) await s.revoke(cur.key_id);
  }

  async function finish() {
    if (!ho) return;
    const left = ho.rows.length - ho.done;
    const text = left
      ? `${left} of ${ho.rows.length} files have no version signed with both keys yet. Players of those files refuse versions signed by ${ho.to.name} alone. Finish the hand-over anyway? ${ho.from.name} then signs nothing more.`
      : `Every file signed with ${ho.from.name} has a version signed with both keys. Finish the hand-over? ${ho.from.name} then signs nothing more.`;
    if (await ask(text, 'Finish the hand-over', 'Finish the hand-over')) await s.finish(ho.from.key_id);
  }

  async function trustPreview() {
    if (!trustText.trim() && !trustFile) return void (trustSeen = null);
    const r = await s.previewTrust({ text: trustText.trim() || undefined, path: trustText.trim() ? undefined : (trustFile ?? undefined), name: trustName.trim() || undefined });
    if (r !== undefined) trustSeen = r;
  }

  async function trustPick() {
    const d = await dialogs();
    const picked = await d?.open({ multiple: false, title: "An author's public key", filters: [{ name: 'Public keys and trust lists', extensions: ['pub', 'toml', 'txt'] }] });
    if (typeof picked !== 'string') return;
    trustFile = picked;
    trustText = '';
    await trustPreview();
  }

  async function trustAdd() {
    const added = await s.addTrust({ text: trustText.trim() || undefined, path: trustText.trim() ? undefined : (trustFile ?? undefined), name: trustName.trim() || undefined });
    if (added) {
      panel = null;
      trustText = trustName = '';
      trustFile = null;
      trustSeen = null;
    }
  }

  async function untrust(kid: string, name: string) {
    if (await ask(`Take ${name} off the list? Files ${name} signed still work, without the mark of a known author.`, 'Stop trusting an author', 'Take it off')) await s.removeTrust(kid);
  }

  const busy = $derived(s.busy !== null);
  const can = $derived(!!cur && !noKeychain && !busy);
</script>

<Head title="Signing keys" note="Your keys prove a cheat file comes from you. Runtimes take a new version only if it carries a key of the version before." />
{#if noKeychain}<p class="st bad warnline">{s.keychain?.message}</p>{/if}

<div class="box">
  <div class="thead" style="grid-template-columns:{COLS};padding:0 14px"><span>Name</span><span>Public key</span><span>Made</span><span>Signs</span><span></span></div>
  {#each keys as k (k.key_id)}
    {@const st = keyState(k, keys)}
    <button type="button" class="row" class:on={cur?.key_id === k.key_id} aria-pressed={cur?.key_id === k.key_id} style="grid-template-columns:{COLS};padding:0 14px;min-height:50px" onclick={() => (sel = k.key_id)}>
      <span class="kn">{k.name}</span>
      <span class="mono small" title={k.key_id}>{keyLabel(k.key_id)}</span>
      <span class="mono small">{k.created}</span>
      <span class="ink2">{signsWords(k.key_id, library.index)}</span>
      <span class="st {st.cls}">{st.text}</span>
    </button>
  {:else}
    <div class="empty note">No key yet. Make one to sign your releases, or bring one in from a key file or a backup.</div>
  {/each}
  <div class="acts">
    <Button variant="pri" disabled={noKeychain || busy} onclick={() => show('new')}>New key</Button>
    <Button disabled={!cur || cur.state === 'revoked'} onclick={copyPublic}>Copy public key</Button>
    <Button disabled={!can || cur?.hasSecret === false || cur?.state === 'revoked'} onclick={() => show('backup')}>Back up, encrypted</Button>
    {#if cur?.state === 'active' && !ho}<Button disabled={!can} onclick={() => show('rotate')}>Hand over to a new key</Button>{/if}
    {#if cur && cur.state !== 'revoked'}<Button variant="bad" class="push" disabled={busy} onclick={revoke}>Revoke {cur.name}</Button>{/if}
  </div>
  <div class="more">
    <button type="button" class="link" disabled={noKeychain || busy} onclick={importKey}>Import a key file</button>
    <button type="button" class="link" disabled={noKeychain || busy} onclick={pickRestore}>Restore a backup</button>
    <button type="button" class="link" disabled={!cur || cur.state === 'revoked'} onclick={savePublic}>Save the public key as a file</button>
  </div>
  {#if panel === 'new'}
    <div class="panel" transition:slide={{ duration: ms(MID), easing: ease }}>
      <Field label="Name of the new key, as players read it" bind:value={name} placeholder="Mine" onkeydown={(e: KeyboardEvent) => e.key === 'Enter' && name.trim() && void create()} />
      <span class="note">Its secret goes into the keychain. Mistel shows it to no one and never writes it to a file you did not ask for.</span>
      <div class="row2"><Button variant="pri" disabled={!name.trim() || busy} onclick={create}>Make the key</Button><Button onclick={() => (panel = null)}>Cancel</Button></div>
    </div>
  {:else if panel === 'rotate' && cur}
    <div class="panel" transition:slide={{ duration: ms(MID), easing: ease }}>
      <Field label="Name of the key {cur.name} hands over to" bind:value={name} />
      <span class="note">Each of your files then signs one version with both keys, so that runtimes that know only {cur.name} take it and learn the new key. After that, the new key signs alone.</span>
      <div class="row2"><Button variant="pri" disabled={!name.trim() || busy} onclick={rotate}>Make the new key</Button><Button onclick={() => (panel = null)}>Cancel</Button></div>
    </div>
  {:else if panel === 'backup' && cur}
    {@const problem = passphraseProblem(pass, again)}
    <div class="panel" transition:slide={{ duration: ms(MID), easing: ease }}>
      <div class="two">
        <Field label="Passphrase for the backup of {cur.name}" type="password" autocomplete="new-password" bind:value={pass} />
        <Field label="The passphrase again" type="password" autocomplete="new-password" bind:value={again} />
      </div>
      <span class="note">The backup opens only with this passphrase, and Mistel does not keep it. {pass || again ? (problem ?? '') : 'At least 8 characters.'}</span>
      <div class="row2"><Button variant="pri" disabled={!!problem || busy} onclick={backup}>{s.busy === 'backup' ? 'Encrypting' : 'Save the backup'}</Button><Button onclick={() => (panel = null)}>Cancel</Button></div>
    </div>
  {:else if panel === 'restore' && restoreFrom}
    <div class="panel" transition:slide={{ duration: ms(MID), easing: ease }}>
      <Field label="Passphrase of {baseName(restoreFrom)}" type="password" autocomplete="current-password" bind:value={pass} onkeydown={(e: KeyboardEvent) => e.key === 'Enter' && pass && void restore()} />
      <div class="row2"><Button variant="pri" disabled={!pass || busy} onclick={restore}>{s.busy === 'restore' ? 'Opening' : 'Restore'}</Button><Button onclick={() => (panel = null)}>Cancel</Button></div>
    </div>
  {/if}
</div>

<div class="cols">
  <div class="box">
    {#if ho}
      <div class="bh"><span class="h3">Changing to {ho.to.name}</span><span class="meta push">{ho.done} of {ho.rows.length} file{ho.rows.length === 1 ? '' : 's'} done</span></div>
      {#each ho.rows as r (r.path)}
        <div class="rot"><span class="mono small" title={r.path}>{r.file}</span><span class="mono small">{r.ver}</span><span class="st {r.done ? 'ok' : 'warn'}"><i class="sq {r.done ? 'ok' : 'warn'}"></i>{r.done ? 'Signed with both' : 'Next release signs with both'}</span></div>
      {:else}
        <div class="rot"><span class="note">No file or pack in your library folders is signed with {ho.from.name}.</span></div>
      {/each}
      <div class="note foot">Each file signs one version with both keys, then the next with the new key alone.</div>
      <div class="foot2"><Button disabled={busy} onclick={finish}>Finish the hand-over</Button></div>
    {:else}
      <div class="bh"><span class="h3">Changing keys</span></div>
      <div class="note foot">To change keys, hand the old key over to a new one: releases are then signed with both, until every file has one version that carries both. A key that was exposed is revoked instead: runtimes that learn its id refuse what it signed.</div>
    {/if}
  </div>
  <div class="side">
    <div class="box pad">
      <span class="h3">Where the private keys are</span>
      <span class="note">In Windows Credential Manager, on Linux in the Secret Service. Mistel never writes a private key to a file you did not ask for; a backup is encrypted with your passphrase.</span>
      {#if noKeychain}<span class="st bad">The keychain does not answer now.</span>{/if}
    </div>
    <div class="box pad">
      <span class="h3">Authors you trust</span>
      {#each s.trusted.keys as t (t.key_id)}
        <div class="tr"><span>{t.name}</span><span class="mono meta" title={t.key_id}>{shortId(t.key_id)}</span><button type="button" class="x" aria-label="Stop trusting {t.name}" onclick={() => untrust(t.key_id, t.name)}>Remove</button></div>
      {:else}
        <span class="note">Nobody yet.</span>
      {/each}
      {#each s.trusted.revoked as r (r)}
        <div class="tr"><span class="ink2">No longer trusted</span><span class="mono meta">{shortId(r)}</span><button type="button" class="x" aria-label="Take {r} off" onclick={() => untrust(r, `the key ${r}`)}>Remove</button></div>
      {/each}
      <span class="note">A file or pack signed by an author here shows as verified, with their name. One signed by a key you do not know still works, without that mark; an unsigned one is used like any other.</span>
      {#if panel === 'trust'}
        <div class="tpanel" transition:slide={{ duration: ms(MID), easing: ease }}>
          <label class="f">Their public key, or a trust list<textarea class="fld ta mono" placeholder={'algorithm = "ed25519"\nname = "riverbank"\npublic = "..."'} bind:value={() => trustText, (v) => { trustText = v; trustFile = null; void trustPreview(); }}></textarea></label>
          <Field label="Name, where the text has none" bind:value={() => trustName, (v) => { trustName = v; void trustPreview(); }} />
          {#if trustFile}<span class="note">From {baseName(trustFile)}</span>{/if}
          {#if typeof trustSeen === 'string'}<span class="st bad wrap">{trustSeen}</span>
          {:else if trustSeen}
            {#each trustSeen.keys as k (k.key_id)}<span class="note">Adds <b>{k.name}</b>, key id <span class="mono">{k.key_id}</span></span>{/each}
            {#each trustSeen.revoked as r (r)}<span class="note">No longer trusts the key <span class="mono">{r}</span></span>{/each}
          {/if}
          <div class="row2">
            <Button variant="pri" disabled={!trustSeen || typeof trustSeen === 'string'} onclick={trustAdd}>Trust</Button>
            <Button onclick={trustPick}>From a file</Button>
            <Button onclick={() => (panel = null)}>Cancel</Button>
          </div>
        </div>
      {:else}
        <Button onclick={() => show('trust')}>Add an author's key</Button>
      {/if}
      <Checkbox bind:checked={() => s.settings.askUnknownKeys, (v) => void s.patch({ askUnknownKeys: v })}>Ask before cheats from an unknown key go to a device</Checkbox>
    </div>
  </div>
</div>

<style>
  .box { border: 1px solid var(--rule); border-radius: var(--radius); }
  .pad { padding: 12px 14px; display: flex; flex-direction: column; gap: 8px; }
  .kn { font-weight: 600; }
  .small { font-size: 13px; }
  .ink2 { color: var(--ink2); }
  .empty { padding: 14px; }
  .acts { display: flex; gap: 8px; padding: 12px 14px 6px; flex-wrap: wrap; }
  .acts :global(.push) { margin-left: auto; }
  .more { display: flex; gap: 16px; padding: 0 14px 12px; }
  .link { border: 0; background: none; padding: 2px 0; cursor: pointer; text-decoration: underline; color: var(--ink2); font-size: 13px; }
  .link:disabled { opacity: 0.5; cursor: default; }
  .panel { display: flex; flex-direction: column; gap: 10px; padding: 14px; border-top: 1px solid var(--rule); background: var(--wash); }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .row2 { display: flex; gap: 8px; }
  .cols { display: grid; grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr); gap: 22px; align-items: start; }
  .side { display: flex; flex-direction: column; gap: 12px; }
  .bh { display: flex; align-items: baseline; padding: 12px 14px; border-bottom: 1px solid var(--rule); }
  .rot { display: grid; grid-template-columns: 1fr 60px 1.2fr; gap: 12px; align-items: center; padding: 9px 14px; border-bottom: 1px solid var(--rule); font-size: 14px; }
  .foot { padding: 10px 14px; }
  .foot2 { padding: 0 14px 12px; }
  .tr { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 10px; align-items: center; }
  .x { border: 0; background: none; color: var(--ink3); cursor: pointer; font-size: 13px; padding: 2px 4px; }
  .x:hover { color: var(--bad); }
  .tpanel { display: flex; flex-direction: column; gap: 8px; padding-top: 4px; }
  .ta { height: 84px; padding: 8px 10px; resize: vertical; font-size: 12px; line-height: 1.5; }
  .wrap { white-space: normal; }
  .warnline { margin: 0; white-space: normal; }
  .side :global(.btn) { align-self: flex-start; }
</style>
