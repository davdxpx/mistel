<script lang="ts">
  import Button from '../../components/Button.svelte';
  import State from '../../components/State.svelte';
  import { openSettings } from '$lib/settings/store.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import { pickFile, pickFolder } from './pick';

  interface Props {
    onopenProject?: () => void;
  }

  let { onopenProject }: Props = $props();

  const tc = $derived(studio.toolchainStatus);
  const prog = $derived(studio.toolchainProgress);
  const activeEngine = $derived(
    studio.recompEngines.find((e) => e.active) ??
      studio.recompEngines.find((e) => e.id === (studio.recompEnv.activeEngine ?? 'peanuts')) ??
      null,
  );
  const toolsReady = $derived(
    Boolean(tc ? tc.envInstalled && tc.importerPath : studio.recompDoctorReport?.readyForPack),
  );
  const engineReady = $derived(
    Boolean(tc?.engineConnected ?? activeEngine?.connected),
  );
  const keysReady = $derived(
    Boolean(
      tc?.keysConfigured ??
        studio.recompDoctorReport?.items.some((i) => i.id === 'prod_keys' && i.ok),
    ),
  );

  function fmtBytes(n: number): string {
    if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
    if (n >= 1024) return `${Math.round(n / 1024)} KB`;
    return `${n} B`;
  }

  async function chooseKeys() {
    const p = await pickFile('Select your local prod.keys file', [
      { name: 'Switch keys', extensions: ['keys'] },
    ]);
    if (p) await studio.pickAndSaveProdKeys(p);
  }

  async function linkLocalEngine() {
    const id = activeEngine?.id ?? 'peanuts';
    const p = await pickFolder(`Locate local checkout for ${activeEngine?.name ?? id}`);
    if (p) {
      await studio.connectEngine({ engineId: id, localPath: p, setActive: true, dryRun: false });
      await studio.loadToolchainStatus();
    }
  }
</script>

<div class="gate-wrap">
  <div class="gate">
    <div class="gate-hd">
      <span class="h2">Set up Mistel Studio</span>
      <span class="note">
        Mistel installs its own isolated build tools (Python, Git, CMake, C compiler, and game importer) into its
        private app folder. Nothing needs to be installed on your system beforehand.
      </span>
    </div>

    <div class="gate-cta">
      {#if !studio.toolchainInstalling}
        <Button
          variant="pri"
          disabled={studio.recompConnecting || studio.recompBusy}
          onclick={() => void studio.installToolchain(activeEngine?.id ?? 'peanuts')}
        >
          Install Engine & Build Tools automatically
        </Button>
        <span class="meta">Downloads isolated tools into Mistel's app data folder and connects Peanuts Native.</span>
      {:else}
        <div class="prog-box">
          <div class="ks-line">
            <State fit="warn">Step {prog?.step ?? 1} / {prog?.totalSteps ?? 5}</State>
            <span class="h3">{prog?.message ?? 'Installing...'}</span>
            <span class="push"></span>
            {#if prog && prog.doneBytes > 0}
              <span class="meta mono">
                {fmtBytes(prog.doneBytes)}{prog.totalBytes ? ` / ${fmtBytes(prog.totalBytes)}` : ''}
              </span>
            {/if}
            <Button class="sm" onclick={() => void studio.cancelToolchainInstall()}>Cancel</Button>
          </div>
          <div class="bar"><div class="fill" style="width:{((prog?.step ?? 1) / (prog?.totalSteps ?? 5)) * 100}%"></div></div>
          {#if studio.toolchainLog.length > 0}
            <pre class="logtail">{studio.toolchainLog.slice(-6).join('\n')}</pre>
          {/if}
        </div>
      {/if}
      {#if studio.toolchainError}
        <div class="errnote">{studio.toolchainError}</div>
      {/if}
    </div>

    <div class="ks-box">
      <div class="rowline">
        <div class="rowinfo">
          <div class="ks-line">
            <span class="h3">1. Target Engine ({activeEngine?.name ?? 'Peanuts Native'})</span>
            <State fit={engineReady ? 'ok' : 'warn'}>{engineReady ? 'Connected' : 'Not connected'}</State>
          </div>
          <span class="meta">
            {activeEngine?.localPath ?? 'Official igawa6/peanuts-native repository or an existing local checkout.'}
          </span>
        </div>
        <div class="ks-line">
          <Button class="sm" disabled={studio.toolchainInstalling || studio.recompConnecting} onclick={linkLocalEngine}>
            Link local folder
          </Button>
        </div>
      </div>

      <div class="rowline">
        <div class="rowinfo">
          <div class="ks-line">
            <span class="h3">2. Managed Build Tools & Importer</span>
            <State fit={toolsReady ? 'ok' : 'warn'}>{toolsReady ? 'Ready' : 'Not installed'}</State>
          </div>
          <span class="meta">
            Isolated Python 3.14, Git, CMake, MinGW GCC, and nximport_cli for .nsp/.xci/.nup handling.
          </span>
        </div>
        <div class="ks-line">
          <Button
            class="sm"
            disabled={studio.toolchainInstalling}
            onclick={() => { openSettings('engines'); workspace.go('settings'); }}
          >
            Engines & Keys Settings
          </Button>
        </div>
      </div>

      <div class="rowline">
        <div class="rowinfo">
          <div class="ks-line">
            <span class="h3">3. Your Switch Keys (prod.keys)</span>
            <State fit={keysReady ? 'ok' : 'off'}>{keysReady ? 'Configured' : 'Needed for .nsp/.xci'}</State>
          </div>
          <span class="meta">Stays strictly on this PC. Never uploaded, committed, or exported into kits.</span>
        </div>
        <div class="ks-line">
          <Button class="sm" onclick={() => void chooseKeys()}>
            {keysReady ? 'Change prod.keys' : 'Choose prod.keys'}
          </Button>
        </div>
      </div>
    </div>

    <div class="gate-foot">
      {#if onopenProject}
        <button type="button" class="link meta" onclick={onopenProject}>Open an existing kit project</button>
      {/if}
      <button type="button" class="link meta" onclick={() => (studio.subView = 'verify')}>Verify a .pnk archive</button>
      <button type="button" class="link meta push" onclick={() => (studio.setupDismissed = true)}>
        Continue to Studio anyway
      </button>
    </div>
  </div>
</div>

<style>
  .gate-wrap { flex: 1; overflow: auto; padding: 28px 24px; display: flex; justify-content: center; align-items: flex-start; }
  .gate { width: 100%; max-width: 780px; display: flex; flex-direction: column; gap: 18px; }
  .gate-hd { display: flex; flex-direction: column; gap: 6px; }
  .gate-cta { display: flex; flex-direction: column; gap: 8px; padding: 14px; border: 1px solid var(--rule); border-radius: var(--radius); background: var(--wash); }
  .prog-box { display: flex; flex-direction: column; gap: 8px; }
  .bar { height: 6px; border-radius: 3px; background: var(--rule); overflow: hidden; }
  .fill { height: 100%; background: var(--ink); transition: width var(--t-fast) var(--ease); }
  .logtail { font: 11px/1.5 var(--monof); color: var(--ink2); margin: 0; white-space: pre-wrap; max-height: 110px; overflow: auto; }
  .errnote { font-size: 13px; color: var(--bad); }
  .rowline { display: flex; align-items: center; gap: 14px; padding: 12px 14px; border-bottom: 1px solid var(--rule); flex-wrap: wrap; }
  .rowline:last-child { border-bottom: 0; }
  .rowinfo { flex: 1; min-width: 240px; display: flex; flex-direction: column; gap: 3px; }
  .gate-foot { display: flex; align-items: center; gap: 16px; flex-wrap: wrap; }
  .link { border: 0; background: none; padding: 0; cursor: pointer; text-decoration: underline; }
</style>
