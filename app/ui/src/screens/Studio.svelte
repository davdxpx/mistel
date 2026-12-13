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
  import { pickFolder, pickSave } from './studio/pick';
  import './studio/studio.css';

  /**
   * Kit Studio: build kits only (domain kit). One header per step with its two actions and their shortcuts, the steps
   * as one segment with a state square each, Rehearse or Live for every device step, the step's problem in place,
   * and a confirmation before going live and before the first signed export of a session.
   */
  const TITLES: Record<StudioSubView, string> = {
    recomp: 'Source and Build',
    init: 'Kit Project',
    profile: 'Profile and Patches',
    content: 'Content',
    display: 'Screen Fill',
    lab: 'Device Lab',
    export: 'Export and Sign',
    verify: 'Verify',
  };
  const TAB_LABELS: Record<StudioSubView, string> = {
    recomp: 'Source & Build',
    init: 'Project',
    profile: 'Profile & Patches',
    content: 'Content',
    display: 'Screen Fill',
    lab: 'Device Lab',
    export: 'Export',
    verify: 'Verify',
  };
  const ORDER: StudioSubView[] = ['recomp', 'init', 'profile', 'content', 'display', 'lab', 'export', 'verify'];

  const project = $derived(studio.activeProject);
  const step = $derived(studio.subView);
  const problem = $derived(studio.problems[step] ?? null);
  const live = $derived(!studio.rehearseMode);
  const projectLine = $derived.by(() => {
    if (!project) return 'no kit project open';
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
          ? (studio.recompDiagnoseReport.ok ? 'ok' : 'bad')
          : studio.recompDoctorReport?.readyForIngest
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

  const stepOptions = $derived(ORDER.map((s) => ({ value: s, label: TAB_LABELS[s], fit: tone(s) })));
  const activeEngineId = $derived(studio.recompEnv.activeEngine ?? 'peanuts');

  async function onEngineChange(e: Event & { currentTarget: HTMLSelectElement }) {
    const id = e.currentTarget.value;
    const desc = studio.recompEngines.find((x) => x.id === id);
    await studio.setActiveEngine(id);
    if (desc && !desc.connected) {
      openSettings('engines');
      workspace.go('settings');
    }
  }
  const modeOptions = [
    { value: 'rehearse' as const, label: 'Rehearse' },
    { value: 'live' as const, label: 'Live' },
  ];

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
    return commands.add(
      { id: 'kit.recomp.doctor', label: 'Kit Studio: Check recomp toolchain', when: () => here() && step === 'recomp', run: () => void studio.runRecompDoctor() },
      { id: 'kit.recomp.probe', label: 'Kit Studio: Probe Switch .nsp/.xci files', when: () => here() && step === 'recomp', run: () => void studio.probeSwitchFiles() },
      { id: 'kit.open', label: 'Kit Studio: Open project', keys: 'Ctrl O', when: () => here() && step === 'init', run: () => void openProject() },
      { id: 'kit.create', label: 'Kit Studio: Create kit project', keys: 'Ctrl Enter', when: () => here() && step === 'init', run: () => void studio.initProject() },
      { id: 'kit.profile.check', label: 'Kit Studio: Check patches against dump', when: () => here() && step === 'profile', run: () => void studio.checkPatches() },
      { id: 'kit.profile.save', label: 'Kit Studio: Save typed patches', keys: 'Ctrl S', when: () => here() && step === 'profile', run: () => void studio.savePatches() },
      { id: 'kit.verify.run', label: 'Kit Studio: Verify package archive', keys: 'Ctrl Enter', when: () => here() && step === 'verify', run: () => void studio.verify() },
      { id: 'kit.save', label: 'Kit Studio: Save recipe', keys: 'Ctrl S', when: () => here() && step === 'content', run: () => void studio.saveRecipeToProject() },
      { id: 'kit.run', label: 'Kit Studio: Run on every shape', keys: 'F5', when: () => here() && (step === 'lab' || step === 'display'), run: () => (step === 'display' ? (studio.subView = 'lab') : void studio.runLabSmoke(device.adb)) },
      { id: 'kit.seeds', label: 'Kit Studio: Pull seeds', keys: 'Ctrl P', when: () => here() && step === 'lab', run: () => void studio.pullLabSeeds(device.adb) },
      { id: 'kit.check', label: 'Kit Studio: Check the kit', keys: 'Ctrl Shift C', when: () => here() && step === 'export', run: () => void studio.exportKit(true) },
      { id: 'kit.export', label: 'Kit Studio: Export the kit', keys: 'Ctrl Enter', when: () => here() && step === 'export', run: () => void studio.exportKit(false) },
    );
  });
</script>

<div class="studio">
  <PageHeader title={TITLES[step]} sub={projectLine} mono>
    {#if step === 'recomp'}
      <Button disabled={studio.recompBusy} onclick={() => void studio.probeSwitchFiles()}>Probe</Button>
      <Button variant="pri" disabled={studio.recompBusy} onclick={() => void studio.runRecompIngest()}>
        {live ? 'Ingest (.nup)' : 'Plan ingest'}
      </Button>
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
      <Button keys="F5" onclick={() => (studio.subView = 'lab')}>Try on the device</Button>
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
    <Segment options={stepOptions} bind:value={studio.subView} label="Studio workbench tools" />
    <span class="push"></span>
    <label class="engpick">
      <span class="meta">Engine</span>
      <select class="engsel" value={activeEngineId} onchange={(e) => void onEngineChange(e)} aria-label="Target engine">
        {#each studio.recompEngines as eng (eng.id)}
          <option value={eng.id}>
            {eng.name}{eng.connected ? '' : eng.status === 'planned' ? ' (planned)' : ' (setup needed)'}
          </option>
        {:else}
          <option value="peanuts">Peanuts Native</option>
        {/each}
      </select>
    </label>
    <Button class="sm" disabled={studio.openProjectBusy} onclick={openProject}>Open project</Button>
    <Segment options={modeOptions} bind:value={() => (live ? 'live' : 'rehearse'), (v) => studio.setLive(v === 'live')} label="Device mode" />
  </div>

  {#if problem}
    <div class="probwrap"><ProblemBox {problem} onaction={(id) => void act(id)} ondismiss={() => studio.clearProblem(step)} /></div>
  {/if}

  {#if step === 'recomp'}<RecompStep />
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
      note="From now on push, smoke runs and seed pulls touch the device. Asked once per session."
      rows={[
        { label: 'App', value: studio.labTargets.find((t) => t.id === studio.labSelectedTargetId)?.target ?? 'the selected test build', mono: true },
        { label: 'Save', value: 'a DM_SAVE copy; your own save is never written' },
        { label: 'Kit', value: studio.labArtifactPath || 'the last export, SHA-256 checked after copy', mono: true },
      ]}
      confirmLabel="Go live"
      cancelLabel="Stay in Rehearse"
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
  .stepbar { display: flex; align-items: center; gap: 10px; padding: 12px 24px; border-bottom: 1px solid var(--rule); flex-wrap: wrap; }
  .engpick { display: flex; align-items: center; gap: 6px; }
  .engsel { height: 28px; padding: 0 8px; border: 1px solid var(--rule2); border-radius: var(--radius); background: var(--paper); color: var(--ink); font: 13px var(--sans); }
  .probwrap { padding: 12px 24px 0; }
</style>
