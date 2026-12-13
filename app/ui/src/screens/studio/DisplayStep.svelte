<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import ScreenFillCanvas from '../../components/ScreenFillCanvas.svelte';
  import Segment from '../../components/Segment.svelte';
  import State from '../../components/State.svelte';
  import TableHead from '../../components/TableHead.svelte';
  import { ASPECT_PRESETS, INSET_PRESETS } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import type { OperationMode, SafeInsets } from '$lib/studio/types';
  import { pickFile } from './pick';

  /** Step 3: the display plan for each screen shape, live, with the safe insets of real handhelds and phones. */
  const dp = $derived(studio.displayReport);
  let ghosts = $state(true);
  let movie = $state(false);
  const aspectOptions = ASPECT_PRESETS.map((a) => ({ value: a as string, label: a === '20:9' ? '20:9 Thor' : a }));
  const modeOptions: { value: OperationMode; label: string }[] = [
    { value: 'handheld', label: 'Handheld 720p' },
    { value: 'docked', label: 'Docked 1080p' },
  ];
  const sides: (keyof SafeInsets)[] = ['left', 'top', 'right', 'bottom'];
  const COLS = '150px 90px 140px minmax(0,1fr) 130px';

  // Re-plan shortly after any input changes.
  $effect(() => {
    const screen = studio.screenTomlPath.trim();
    void studio.aspect;
    void studio.displayMode;
    void studio.insetsText;
    void studio.panesJsonPath;
    void studio.displayBlytPath;
    if (!screen || !studio.aspect.trim()) return;
    const t = setTimeout(() => void studio.planDisplay(), 100);
    return () => clearTimeout(t);
  });

  function setSide(side: keyof SafeInsets, value: number) {
    studio.setInsets({ ...studio.insets, [side]: value / 1000 });
  }

  async function pickLayout() {
    const p = await pickFile('A Nintendo layout (.bflyt, .szs or .sarc)', [{ name: 'Nintendo layout', extensions: ['bflyt', 'szs', 'sarc'] }], studio.dumpLink?.path ?? undefined);
    if (p) {
      studio.panesJsonPath = '';
      studio.displayBlytPath = p;
    }
  }

  async function pickScreen() {
    const p = await pickFile('display/screen.toml', [{ name: 'Screen rules', extensions: ['toml'] }]);
    if (p) studio.screenTomlPath = p;
  }
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <Segment options={aspectOptions} bind:value={studio.aspect} label="Screen shape" />
      <Segment options={modeOptions} bind:value={studio.displayMode} label="Base resolution" />
      <span class="h3 mono push">{dp ? `${dp.resolution.width} x ${dp.resolution.height}` : ''}</span>
    </div>
    <div class="ks-pad">
      {#if dp}
        <div class="ks-stage"><div class="ks-bezel"><ScreenFillCanvas report={dp} {ghosts} {movie} /></div></div>
        <div class="ks-legend">
          <span><i style="border-color:var(--ink)"></i>placed pane</span>
          <span><i style="border-color:var(--ink3);border-top-style:dashed"></i>where it sat at 16:9</span>
          <span><i style="border-color:var(--cell-warn);border-top-style:dashed"></i>safe area</span>
          <span><i style="border-color:var(--cell-bad)"></i>moved in by an inset</span>
          <span><i style="border-color:var(--leafdk)"></i>the 16:9 frame</span>
          <span class="push"><Checkbox bind:checked={ghosts}>16:9 ghosts</Checkbox></span>
          <Checkbox bind:checked={movie}>Movies</Checkbox>
        </div>
        {#each dp.warnings as w, i (i)}<div class="note warn">{w}</div>{/each}
      {:else if !studio.screenTomlPath.trim()}
        <div class="ks-empty">
          <span class="h2">No display rules yet</span>
          <span class="note">Open or create a kit project; its display/screen.toml is planned here for every screen shape.</span>
          <div class="ks-line"><Button onclick={pickScreen}>Choose display/screen.toml</Button></div>
        </div>
      {:else}
        <div class="ks-empty"><span class="note">{studio.displayBusy ? 'Planning' : 'Pick a shape to plan.'}</span></div>
      {/if}
    </div>
    {#if dp?.ui}
      <TableHead columns={COLS} labels={['Pane', 'Role', 'Anchor', 'Placed at', 'Moved by']} />
      {#each dp.ui.panes as p (p.id)}
        <div class="row" style="grid-template-columns:{COLS};cursor:default;{p.safeAreaClamped ? 'background:var(--warnbg)' : ''}">
          <span class="ks-mono13">{p.id}</span>
          <span class="mono meta">{p.role}</span>
          <span class="ks-mono13">{p.anchor}</span>
          <span class="ks-mono13">{Math.round(p.placed.x)}, {Math.round(p.placed.y)}</span>
          {#if p.safeAreaClamped}<State fit="warn">the inset</State>{:else}<span class="mono meta">{Math.round(p.deltaX)}, {Math.round(p.deltaY)}</span>{/if}
        </div>
      {/each}
      {#each dp.ui.warnings as w (w.paneId + w.code)}<div class="ks-pad note warn" style="padding-top:8px;padding-bottom:0">{w.paneId}: {w.message}</div>{/each}
    {/if}
  </section>

  <aside class="ks-insp">
    <InspectorSection title="Safe insets" meta="per edge">
      <div class="ks-chips">
        {#each INSET_PRESETS as p (p.id)}<button type="button" class="ks-chip" onclick={() => studio.setInsets({ ...p.insets })}>{p.label}</button>{/each}
      </div>
      {#each sides as side (side)}
        <label class="slider"><span>{side}</span><input type="range" min="0" max="80" step="5" value={Math.round(studio.insets[side] * 1000)} oninput={(e) => setSide(side, Number(e.currentTarget.value))} /><output>{(studio.insets[side] * 100).toFixed(1)}%</output></label>
      {/each}
      <span class="meta">Android cutouts and rounded corners; HUD groups stay inside, the world fills to the glass.</span>
    </InspectorSection>
    <InspectorSection title="Camera and movies">
      {#if dp}
        <dl class="kv">
          <dt>Field of view</dt><dd class="ks-mono13">{dp.camera.fovMode}</dd>
          <dt>Movies</dt><dd class="ks-mono13">{dp.camera.movie.fitKind}</dd>
          <dt>Shape</dt><dd class="ks-mono13">{dp.resolution.orientation}</dd>
          <dt>Grade</dt><dd class="ks-mono13">{dp.grade}</dd>
        </dl>
      {/if}
      <span class="note">Movies fit as pillarbox or letterbox and never stretch; at 16:9 they fill the screen.</span>
    </InspectorSection>
    <InspectorSection title="What a change costs players">
      <div class="ks-box">
        <div class="ks-bl" style="grid-template-columns:1fr auto"><span>[ui] or display/ui_*.toml</span><State fit="warn">content, seconds</State></div>
        <div class="ks-bl" style="grid-template-columns:1fr auto"><span>[resolution] or [camera]</span><State fit="bad">code, Update pack</State></div>
      </div>
      <span class="meta">Decided by what changed between two kit versions, not by which tables exist.</span>
    </InspectorSection>
    <InspectorSection title="Rules and layout" collapsible open={false}>
      <div class="ks-pick"><Field label="display/screen.toml" mono bind:value={studio.screenTomlPath} /><Button onclick={pickScreen}>Browse</Button></div>
      <div class="ks-pick"><Field label="HUD layout (.bflyt)" mono placeholder="from the dump" bind:value={studio.displayBlytPath} /><Button onclick={pickLayout}>Browse</Button></div>
    </InspectorSection>
  </aside>
</div>

<style>
  .slider { display: grid; grid-template-columns: 56px minmax(0, 1fr) 48px; align-items: center; gap: 8px; font-size: 13px; color: var(--ink2); }
  .slider input { accent-color: #171a12; width: 100%; }
  .slider output { font: 12px var(--monof); text-align: right; color: var(--ink); }
</style>
