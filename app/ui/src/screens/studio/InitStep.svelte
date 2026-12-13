<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import Segment from '../../components/Segment.svelte';
  import State from '../../components/State.svelte';
  import { formatBytes, kitTargets, targetDisplayLabel, VERSION_PRESETS } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import { pickFolder } from './pick';

  /** Step 1: read the dump, name its version, create the kit project (kit targets only), and keep the dump linked. */
  const dr = $derived(studio.dumpReport);
  const kits = $derived(kitTargets(studio.targets));
  const link = $derived(studio.dumpLink);
  const project = $derived(studio.activeProject);

  $effect(() => {
    if (!studio.initDumpDir.trim() && studio.recompIngestReport?.extractedModules.length && studio.effectiveWorkDir) {
      studio.initDumpDir = studio.effectiveWorkDir;
    }
  });
  const versionOptions = VERSION_PRESETS.map((v) => ({ value: v as string, label: v }));
  const presetVersion = $derived((VERSION_PRESETS as readonly string[]).includes(studio.initVersion.trim()));
  let customVersion = $state('');

  const planned = $derived(
    studio.initReport?.createdFiles.length
      ? [...studio.initReport.createdFiles, 'content/']
      : ['mistel.toml', 'compat.toml', 'display/screen.toml', 'profile/game.tsv', 'content/'],
  );

  async function browseDump() {
    const p = await pickFolder('Your dump folder (with exefs/ or romfs/)', studio.initDumpDir || undefined);
    if (p) {
      studio.initDumpDir = p;
      await studio.inspectDump();
    }
  }

  async function browseProject() {
    const p = await pickFolder('Kit project folder', studio.initProjectDir || undefined);
    if (p) studio.initProjectDir = p;
  }

  async function relink() {
    const p = await pickFolder('The dump of this game', link?.path ?? undefined);
    if (p) await studio.linkDump(p);
  }
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-pad">
      <div class="ks-pick">
        <Field label="Your dump folder, made from your own console" mono placeholder="path/to/0100000000ABC000" bind:value={studio.initDumpDir} />
        <Button onclick={browseDump}>Browse</Button>
        <Button variant={dr ? 'plain' : 'pri'} disabled={studio.dumpBusy} onclick={() => void studio.inspectDump()}>
          {studio.dumpBusy ? 'Reading' : dr ? 'Read again' : 'Read the dump'}
        </Button>
      </div>

      {#if dr}
        <div class="ks-box">
          <div class="ks-bh"><span class="h3">What Mistel read</span><span class="meta push">nothing copied, nothing written</span></div>
          <div class="ks-bl" style="grid-template-columns:170px 1fr auto"><span class="mute">Title ID</span><span class="ks-mono13">{dr.titleId ?? 'not found'}</span><i class="sq {dr.titleId ? 'ok' : 'warn'}"></i></div>
          <div class="ks-bl" style="grid-template-columns:170px 1fr auto"><span class="mute">Main Build ID</span><span class="ks-mono13">{dr.mainBuildId16 ?? 'not found'}</span><i class="sq {dr.mainBuildId16 ? 'ok' : 'warn'}"></i></div>
          <div class="ks-bl" style="grid-template-columns:170px 1fr auto"><span class="mute">Engine</span><span class="ks-mono13">{dr.romfs.engineHint ?? 'unknown'}{dr.romfs.markers.length ? `, from ${dr.romfs.markers[0]}` : ''}</span><i class="sq {dr.romfs.engineHint ? 'ok' : 'off'}"></i></div>
          <div class="ks-bl" style="grid-template-columns:170px 1fr auto"><span class="mute">RomFS</span><span>{dr.romfs.present ? `${dr.romfs.fileCount} files, ${dr.romfs.dirCount} folders, ${formatBytes(dr.romfs.totalBytes)}` : 'not found'}</span><i class="sq {dr.romfs.present ? 'ok' : 'warn'}"></i></div>
          {#each dr.modules as m (m.name)}
            <div class="ks-bl" style="grid-template-columns:170px 1fr auto"><span class="mute ks-mono13">exefs/{m.name}</span><span>{m.isNso ? (m.headerValid ? 'NSO0, header valid' : 'NSO0, header invalid') : 'raw'}, {formatBytes(m.size)}</span><i class="sq {m.issues.length ? 'warn' : 'ok'}"></i></div>
          {/each}
          {#each dr.warnings as w, i (i)}<div class="ks-bn warn">{w}</div>{/each}
        </div>

        <div class="ks-line">
          <span class="h3">Game version of this dump</span>
          <span class="meta">The Build ID is certain; the version is the name players see.</span>
        </div>
        <div class="ks-line">
          <Segment options={versionOptions} bind:value={() => (presetVersion ? studio.initVersion.trim() : ''), (v) => (studio.initVersion = v)} label="Game version" />
          <Field aria-label="Other version" mono placeholder="other" style="width:120px" bind:value={() => (presetVersion ? customVersion : studio.initVersion), (v) => { customVersion = v; if (v.trim()) studio.initVersion = v.trim(); }} />
        </div>

        <div class="ks-box">
          <div class="ks-bh"><span class="h3">Kit targets</span><span class="meta push">domain = "kit" only</span></div>
          {#each kits as t (t.id)}
            <label class="ks-bl" style="grid-template-columns:20px 1fr auto;cursor:pointer">
              <input class="chkin" type="checkbox" checked={studio.initTargets.includes(t.id)} onchange={() => studio.toggleInitTarget(t.id)} />
              <span style="font-weight:500">{targetDisplayLabel(t)}</span><span class="meta">{t.description}</span>
            </label>
          {/each}
        </div>

        <div class="ks-pick">
          <Field label="Kit project folder" mono placeholder="path/to/kit-project" bind:value={studio.initProjectDir} />
          <Button onclick={browseProject}>Browse</Button>
        </div>
        <Field label="Kit name" placeholder="From the dump" bind:value={studio.initName} />
        <Checkbox bind:checked={studio.initForce}>Overwrite an existing mistel.toml in that folder</Checkbox>

        {#if studio.initReport}
          <div class="ks-box">
            <div class="ks-bh"><State fit="ok">Kit project created</State><span class="meta push ks-mono13">{studio.initReport.manifestPath}</span></div>
            {#each studio.initReport.warnings as w, i (i)}<div class="ks-bn warn">{w}</div>{/each}
            <div class="ks-bn">The dump is linked on this computer. Next: change menu text in Content, then plan the screen.</div>
          </div>
        {/if}
      {:else if project}
        <div class="ks-empty">
          <span class="h2">{project.name}</span>
          <span class="note">Opened {project.manifestPath}. Builds {project.builds.join(', ') || 'none yet'}; {project.contentRecipes.length} content recipe(s); {project.hasDisplayConfig ? 'display/screen.toml present' : 'no display rules yet'}.</span>
          <div class="ks-line"><Button variant="pri" onclick={() => (studio.subView = 'content')}>Continue to Content</Button></div>
        </div>
      {:else}
        <div class="ks-empty">
          <span class="h2">Start a kit from your dump</span>
          <span class="note">Mistel reads the Title ID, the Build ID of main and the engine, then shows the files it will create. Or open a kit project you already have.</span>
        </div>
      {/if}
    </div>
  </section>

  <aside class="ks-insp">
    <InspectorSection title="Dump link" meta="this computer only">
      {#if !project}
        <span class="note">After Create, Mistel remembers this dump for the project, on this computer only. It never goes into mistel.toml or the kit.</span>
      {:else if !link || link.state === 'unlinked'}
        <span class="note">No dump is linked to this project on this computer.</span>
        <Button onclick={relink}>Link a dump</Button>
      {:else}
        <dl class="kv">
          <dt>State</dt>
          <dd>
            {#if link.state === 'linked'}<State fit="ok">Linked, checked on open</State>
            {:else if link.state === 'missing'}<State fit="warn">Not where it was</State>
            {:else if link.state === 'other_build'}<State fit="warn">Version not in the kit</State>
            {:else}<State fit="bad">Another game</State>{/if}
          </dd>
          <dt>Folder</dt><dd class="ks-hash">{link.path ?? '-'}</dd>
          <dt>Matches</dt><dd class="ks-mono13">{link.matchedVersion ? `${link.matchedVersion}, main ${(link.mainBuild ?? '').slice(0, 8)}` : '-'}</dd>
          <dt>Used by</dt><dd>Content, Screen Fill, Verify</dd>
        </dl>
        <div class="ks-line">
          <Button disabled={studio.dumpBusy2} onclick={relink}>{link.state === 'linked' ? 'Link another dump' : 'Find the dump'}</Button>
          <Button onclick={() => void studio.unlinkDump()}>Forget</Button>
        </div>
      {/if}
    </InspectorSection>
    <InspectorSection title="Files the project gets" meta="no game file is copied">
      <pre class="ks-code">{(studio.initProjectDir || project?.projectDir || 'kit-project') + '/\n' + planned.map((f) => '  ' + f).join('\n')}</pre>
    </InspectorSection>
    {#if project}
      <InspectorSection title="Project">
        <dl class="kv">
          <dt>Id</dt><dd class="ks-mono13">{project.id}</dd>
          <dt>Title ID</dt><dd class="ks-mono13">{project.titleId}</dd>
          <dt>Builds</dt><dd class="ks-mono13">{project.builds.join(', ') || 'none'}</dd>
          <dt>Engine</dt><dd class="ks-mono13">{project.engine}</dd>
          <dt>Seeds</dt><dd class="ks-hash">{project.seedsDir}</dd>
        </dl>
      </InspectorSection>
    {/if}
  </aside>
</div>

<style>
  .chkin { width: 16px; height: 16px; accent-color: #171a12; margin: 0; }
</style>
