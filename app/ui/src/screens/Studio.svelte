<script lang="ts">
  import { onMount } from 'svelte';
  import Button from '../components/Button.svelte';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import PageHeader from '../components/PageHeader.svelte';
  import ProblemBox from '../components/ProblemBox.svelte';
  import Segment from '../components/Segment.svelte';
  import { commands } from '$lib/commands.svelte';
  import { device } from '$lib/device/store.svelte';
  import { openSettings } from '$lib/settings/store.svelte';
  import { studio } from '$lib/studio/store.svelte';
  import type { StudioSubView } from '$lib/studio/types';
  import { toasts } from '$lib/toasts.svelte';
  import { workspace } from '$lib/workspace.svelte';
  import ContentStep from './studio/ContentStep.svelte';
  import DisplayStep from './studio/DisplayStep.svelte';
  import ExportStep from './studio/ExportStep.svelte';
  import InitStep from './studio/InitStep.svelte';
  import LabStep from './studio/LabStep.svelte';
  import ProfileStep from './studio/ProfileStep.svelte';
  import RecompStep from './studio/RecompStep.svelte';
  import VerifyStep from './studio/VerifyStep.svelte';
  import { pickFile, pickFolder, pickSave } from './studio/pick';
  import './studio/studio.css';

  type PrimaryArea = 'build' | 'editor' | 'lab' | 'release';
  type EditorSubView = 'init' | 'profile' | 'content' | 'display';
  type ReleaseSubView = 'export' | 'verify';

  const TITLES: Record<StudioSubView, string> = {
    recomp: 'Game and Build',
    init: 'Kit Project',
    profile: 'Runtime and Patches',
    content: 'Text and Content',
    display: 'Screen Fill',
    lab: 'Device Lab',
    export: 'Export and Sign',
    verify: 'Verify Archive',
  };

  let lastEditorTab = $state<EditorSubView>('init');
  let lastReleaseTab = $state<ReleaseSubView>('export');

  const project = $derived(studio.activeProject);
  const step = $derived(studio.subView);
  const problem = $derived(studio.problems[step] ?? null);
  const live = $derived(!studio.rehearseMode);

  const area = $derived<PrimaryArea>(
    step === 'recomp'
      ? 'build'
      : step === 'lab'
        ? 'lab'
        : step === 'export' || step === 'verify'
          ? 'release'
          : 'editor',
  );

  $effect(() => {
    if (step === 'init' || step === 'profile' || step === 'content' || step === 'display') {
      lastEditorTab = step;
    } else if (step === 'export' || step === 'verify') {
      lastReleaseTab = step;
    }
  });

  const projectLine = $derived.by(() => {
    if (!project) return 'No kit project open';
    const link = project.dump;
    const build = link?.matchedVersion
      ? `build ${link.matchedVersion} (${(link.mainBuild ?? '').slice(0, 8)})`
      : `builds ${project.builds.join(', ') || 'none'}`;
    return `${project.name}, ${project.titleId}, ${build}, ${project.projectDir}`;
  });

  function tone(s: StudioSubView): 'ok' | 'warn' | 'bad' | 'off' {
    const p = studio.problems[s];
    if (p) return p.severity === 'warn' ? 'warn' : 'bad';
    switch (s) {
      case 'recomp':
        return studio.recompDiagnoseReport
          ? studio.recompDiagnoseReport.ok
            ? 'ok'
            : 'bad'
          : studio.setupComplete
            ? 'ok'
            : 'off';
      case 'profile':
        return studio.patchesReport
          ? !studio.patchesReport.valid
            ? 'bad'
            : studio.patchesReport.dumpChecked || studio.runtimeDoc?.present
              ? 'ok'
              : 'off'
          : studio.runtimeDoc?.present
            ? 'ok'
            : 'off';
      case 'verify':
        return studio.verifyReport ? (studio.verifyReport.ok ? 'ok' : 'bad') : 'off';
      case 'init':
        return project ? 'ok' : 'off';
      case 'content':
        return studio.contentMergeReport?.conflicts.length ? 'warn' : studio.lastSavedRecipe ? 'ok' : 'off';
      case 'display':
        return studio.displayReport ? (studio.displayReport.ui?.panes.some((p) => p.safeAreaClamped) ? 'warn' : 'ok') : 'off';
      case 'lab': {
        const run = studio.labRuns[studio.labRuns.length - 1];
        return run ? (run.runs.some((r) => r.missingShaders.length || r.errorLines.length) ? 'warn' : 'ok') : 'off';
      }
      case 'export':
        return studio.exportReport?.written ? 'ok' : 'off';
    }
  }

  function worstTone(list: StudioSubView[]): 'ok' | 'warn' | 'bad' | 'off' {
    const fits = list.map(tone);
    if (fits.includes('bad')) return 'bad';
    if (fits.includes('warn')) return 'warn';
    if (fits.includes('ok')) return 'ok';
    return 'off';
  }

  const areaOptions = $derived([
    { value: 'build' as PrimaryArea, label: 'Game & Build', fit: tone('recomp') },
    { value: 'editor' as PrimaryArea, label: 'Kit Editor', fit: worstTone(['init', 'profile', 'content', 'display']) },
    { value: 'lab' as PrimaryArea, label: 'Device Lab', fit: tone('lab') },
    { value: 'release' as PrimaryArea, label: 'Export & Verify', fit: worstTone(['export', 'verify']) },
  ]);

  const editorOptions = $derived([
    { value: 'init' as EditorSubView, label: 'Overview', fit: tone('init') },
    { value: 'profile' as EditorSubView, label: 'Runtime & Patches', fit: tone('profile') },
    { value: 'content' as EditorSubView, label: 'Text & Content', fit: tone('content') },
    { value: 'display' as EditorSubView, label: 'Screen Fill', fit: tone('display') },
  ]);

  const releaseOptions = $derived([
    { value: 'export' as ReleaseSubView, label: 'Export & Sign', fit: tone('export') },
    { value: 'verify' as ReleaseSubView, label: 'Verify Archive', fit: tone('verify') },
  ]);

  const modeOptions = [
    { value: 'rehearse' as const, label: 'Preview only' },
    { value: 'live' as const, label: 'Run live' },
  ];

  const activeEngineDesc = $derived(
    studio.recompEngines.find((e) => e.active) ??
      studio.recompEngines.find((e) => e.id === (studio.recompEnv.activeEngine ?? 'peanuts')) ??
      null,
  );

  function selectArea(next: PrimaryArea) {
    if (next === 'build') studio.subView = 'recomp';
    else if (next === 'editor') studio.subView = lastEditorTab;
    else if (next === 'lab') studio.subView = 'lab';
    else studio.subView = lastReleaseTab;
  }

  async function openProject() {
    const p = await pickFolder('Open a kit project (mistel.toml)');
    if (p) await studio.openProject(p);
  }

  async function chooseOutput() {
    const p = await pickSave('Save the kit', studio.exportOutput || 'kit.pnk', [{ name: 'Peanuts Native Kit', extensions: ['pnk'] }]);
    if (p) {
      studio.exportOutput = p;
      studio.clearProblem('export');
    }
  }

  async function findDump() {
    const p = await pickFolder('The dump of this game', studio.dumpLink?.path ?? undefined);
    if (p) await (project ? studio.linkDump(p) : ((studio.initDumpDir = p), studio.inspectDump()));
  }

  /** The buttons of a problem, by the ids the core gives them. */
  async function act(id: string) {
    switch (id) {
      case 'install_toolchain':
        return studio.installToolchain();
      case 'open_engines':
        openSettings('engines');
        return workspace.go('settings');
      case 'pick_keys': {
        const p = await pickFile('Select your local prod.keys file', [{ name: 'Switch keys', extensions: ['keys'] }]);
        if (p) return studio.pickAndSaveProdKeys(p);
        return;
      }
      case 'browse_dump':
      case 'find_dump':
        return findDump();
      case 'unlink_dump':
        return studio.unlinkDump();
      case 'add_build':
        studio.subView = 'init';
        toasts.show('Add this build with Initialize, giving its version; the Build ID is read from the dump', 'warn');
        return;
      case 'install_adb':
        await device.installAdb();
        return studio.discoverLab(device.adb);
      case 'choose_adb':
        openSettings('devices');
        return workspace.go('settings');
      case 'look_again':
        return studio.discoverLab(device.adb);
      case 'use_test_build': {
        const t = studio.labTargets.find((x) => x.usable);
        studio.clearProblem('lab');
        if (t) return studio.selectLabTarget(t.id, device.adb);
        return;
      }
      case 'open_recipe':
        studio.subView = 'content';
        return;
      case 'choose_output':
        return chooseOutput();
      case 'try_again':
        studio.signConfirmed = false;
        return studio.exportKit(false);
      case 'manage_keys':
        openSettings('keys');
        return workspace.go('settings');
    }
  }

  const here = () => workspace.screen === 'studio' && !workspace.active && studio.pendingConfirm === null;

  onMount(() => {
    void studio.loadTargets();
    void studio.loadRecompEnv();
    void studio.loadToolchainStatus();
    return commands.add(
      { id: 'kit.recomp.doctor', label: 'Studio: Check build environment', when: () => here() && step === 'recomp', run: () => void studio.runRecompDoctor() },
      { id: 'kit.recomp.probe', label: 'Studio: Probe game files', when: () => here() && step === 'recomp', run: () => void studio.probeSwitchFiles() },
      { id: 'kit.open', label: 'Studio: Open kit project', keys: 'Ctrl O', when: () => here(), run: () => void openProject() },
      { id: 'kit.create', label: 'Studio: Create kit project', keys: 'Ctrl Enter', when: () => here() && step === 'init', run: () => void studio.initProject() },
      { id: 'kit.profile.check', label: 'Studio: Check patches against dump', when: () => here() && step === 'profile', run: () => void studio.checkPatches() },
      { id: 'kit.profile.save', label: 'Studio: Save typed patches', keys: 'Ctrl S', when: () => here() && step === 'profile', run: () => void studio.savePatches() },
      { id: 'kit.verify.run', label: 'Studio: Verify package archive', keys: 'Ctrl Enter', when: () => here() && step === 'verify', run: () => void studio.verify() },
      { id: 'kit.save', label: 'Studio: Save recipe', keys: 'Ctrl S', when: () => here() && step === 'content', run: () => void studio.saveRecipeToProject() },
      { id: 'kit.run', label: 'Studio: Run on device', keys: 'F5', when: () => here() && (step === 'lab' || step === 'display'), run: () => (step === 'display' ? (studio.subView = 'lab') : void studio.runLabSmoke(device.adb)) },
      { id: 'kit.seeds', label: 'Studio: Pull seeds', keys: 'Ctrl P', when: () => here() && step === 'lab', run: () => void studio.pullLabSeeds(device.adb) },
      { id: 'kit.check', label: 'Studio: Check export', keys: 'Ctrl Shift C', when: () => here() && step === 'export', run: () => void studio.exportKit(true) },
      { id: 'kit.export', label: 'Studio: Export kit', keys: 'Ctrl Enter', when: () => here() && step === 'export', run: () => void studio.exportKit(false) },
    );
  });
</script>

<div class="studio">
  <PageHeader title={TITLES[step]} sub={projectLine} mono>
    {#if step === 'recomp'}
      {#if studio.setupComplete || studio.setupDismissed}
        <Button disabled={studio.recompBusy || studio.recompInputs.length === 0} onclick={() => void studio.runRecompIngest(false)}>
          Prepare game
        </Button>
        <Button variant="pri" disabled={studio.recompBusy || studio.recompInputs.length === 0} onclick={() => void studio.runRecompPack(false)}>
          Build pack
        </Button>
      {:else}
        <Button variant="pri" disabled={studio.toolchainInstalling} onclick={() => void studio.installToolchain()}>
          {studio.toolchainInstalling ? 'Installing tools...' : 'Set up automatically'}
        </Button>
      {/if}
    {:else if step === 'init'}
      <Button keys="Ctrl O" disabled={studio.openProjectBusy} onclick={openProject}>Open project</Button>
      <Button variant="pri" keys="Ctrl Enter" disabled={studio.initBusy || !studio.dumpReport} onclick={() => void studio.initProject()}>
        {studio.initBusy ? 'Creating' : 'Create kit project'}
      </Button>
    {:else if step === 'profile'}
      <Button disabled={studio.patchesBusy} onclick={() => void studio.checkPatches()}>Check patches</Button>
      <Button variant="pri" keys="Ctrl S" disabled={studio.patchesBusy} onclick={() => void studio.savePatches()}>
        {studio.patchesBusy ? 'Saving' : 'Save patches'}
      </Button>
    {:else if step === 'content'}
      <Button disabled={!studio.recipePreview.changedCount} onclick={() => studio.resetAllEdits()}>Reset</Button>
      <Button variant="pri" keys="Ctrl S" disabled={studio.saveBusy || !studio.recipePreview.draft} onclick={() => void studio.saveRecipeToProject()}>Save recipe</Button>
    {:else if step === 'display'}
      <Button keys="F5" onclick={() => (studio.subView = 'lab')}>Try on device</Button>
      <Button variant="pri" disabled={studio.displayBusy} onclick={() => void studio.planDisplay()}>{studio.displayBusy ? 'Planning' : 'Plan again'}</Button>
    {:else if step === 'lab'}
      <Button keys="Ctrl P" disabled={studio.labPulling || !studio.labSelectedTargetId} onclick={() => void studio.pullLabSeeds(device.adb)}>
        {studio.labPulling ? 'Pulling' : 'Pull seeds'}
      </Button>
      <Button variant="pri" keys="F5" disabled={studio.labSmoking || !studio.labSelectedTargetId} onclick={() => void studio.runLabSmoke(device.adb)}>
        {studio.labSmoking ? 'Running' : live ? 'Run on device' : 'Plan the run'}
      </Button>
    {:else if step === 'verify'}
      <Button
        variant="pri"
        keys="Ctrl Enter"
        disabled={studio.verifying || !studio.verifyPath.trim()}
        onclick={() => void studio.verify()}
      >
        {studio.verifying ? 'Verifying' : 'Verify archive'}
      </Button>
    {:else}
      <Button keys="Ctrl Shift C" disabled={studio.exporting} onclick={() => void studio.exportKit(true)}>Check</Button>
      <Button variant="pri" keys="Ctrl Enter" disabled={studio.exporting} onclick={() => void studio.exportKit(false)}>
        {studio.exporting ? 'Working' : studio.exportKeyId ? `Sign and export ${project?.version ?? ''}` : `Export ${project?.version ?? ''} unsigned`}
      </Button>
    {/if}
  </PageHeader>

  <div class="stepbar">
    <Segment options={areaOptions} bind:value={() => area, selectArea} label="Studio areas" />
    <span class="push"></span>
    <Button
      class="sm"
      onclick={() => {
        openSettings('engines');
        workspace.go('settings');
      }}
    >
      Engine: {activeEngineDesc?.name ?? 'Peanuts Native'}
    </Button>
    <Button class="sm" disabled={studio.openProjectBusy} onclick={openProject}>Open project</Button>
    <Segment options={modeOptions} bind:value={() => (live ? 'live' : 'rehearse'), (v) => studio.setLive(v === 'live')} label="Execution mode" />
  </div>

  {#if area === 'editor'}
    <div class="subbar">
      <Segment options={editorOptions} bind:value={() => (step as EditorSubView), (v) => (studio.subView = v)} label="Kit Editor views" />
    </div>
  {:else if area === 'release'}
    <div class="subbar">
      <Segment options={releaseOptions} bind:value={() => (step as ReleaseSubView), (v) => (studio.subView = v)} label="Export and Verify views" />
    </div>
  {/if}

  {#if problem}
    <div class="probwrap"><ProblemBox {problem} onaction={(id) => void act(id)} ondismiss={() => studio.clearProblem(step)} /></div>
  {/if}

  {#if step === 'recomp'}<RecompStep onopenProject={openProject} />
  {:else if step === 'init'}<InitStep />
  {:else if step === 'profile'}<ProfileStep />
  {:else if step === 'content'}<ContentStep />
  {:else if step === 'display'}<DisplayStep />
  {:else if step === 'lab'}<LabStep />
  {:else if step === 'export'}<ExportStep />
  {:else}<VerifyStep />{/if}

  {#if studio.pendingConfirm === 'live'}
    <ConfirmDialog
      title="Run on the device?"
      note="From now on device pushes, smoke runs and seed pulls talk to the selected test build. Asked once per session."
      rows={[
        { label: 'App', value: studio.labTargets.find((t) => t.id === studio.labSelectedTargetId)?.target ?? 'the selected test build', mono: true },
        { label: 'Save', value: 'a DM_SAVE copy; your own save is never written' },
        { label: 'Kit', value: studio.labArtifactPath || 'the last export, SHA-256 checked after copy', mono: true },
      ]}
      confirmLabel="Run live"
      cancelLabel="Keep preview only"
      onanswer={(yes) => void studio.answerConfirm(yes)}
    />
  {:else if studio.pendingConfirm === 'sign'}
    <ConfirmDialog
      title="Sign {project?.name ?? 'the kit'} {project?.version ?? ''}?"
      note="You sign with your own key. Mistel asks once per session; Check never opens the key."
      rows={[
        { label: 'Key', value: studio.exportKeyId, mono: true },
        { label: 'Kit', value: `${project?.id ?? 'kit'} ${project?.version ?? ''}, to ${studio.exportOutput}`, mono: true },
        { label: 'Players see', value: 'Trusted Creator if they trust this key; Local, unsigned for everyone else' },
        { label: 'The private key', value: 'stays in the system keychain; agents and the CLI cannot sign' },
      ]}
      confirmLabel="Sign and export"
      onanswer={(yes) => void studio.answerConfirm(yes)}
    />
  {/if}
</div>

<style>
  .studio { flex: 1; min-height: 0; display: flex; flex-direction: column; position: relative; }
  .stepbar { display: flex; align-items: center; gap: 10px; padding: 10px 24px; border-bottom: 1px solid var(--rule); flex-wrap: wrap; }
  .subbar { display: flex; align-items: center; gap: 10px; padding: 8px 24px; border-bottom: 1px solid var(--rule); background: var(--wash); flex-wrap: wrap; }
  .probwrap { padding: 12px 24px 0; }
</style>
