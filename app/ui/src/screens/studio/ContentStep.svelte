<script lang="ts">
  import Button from '../../components/Button.svelte';
  import Checkbox from '../../components/Checkbox.svelte';
  import Field from '../../components/Field.svelte';
  import InspectorSection from '../../components/InspectorSection.svelte';
  import Segment from '../../components/Segment.svelte';
  import State from '../../components/State.svelte';
  import Switch from '../../components/Switch.svelte';
  import TableHead from '../../components/TableHead.svelte';
  import { COMMON_FEATURE_FLAGS, conflictSummary, filterEntries, formatBytes, inferRecipeKind, joinPath, KIT_RECIPE_LAYERS } from '$lib/studio/model';
  import { studio } from '$lib/studio/store.svelte';
  import type { RecipeLayer } from '$lib/studio/types';
  import { pickFile, pickFiles } from './pick';

  /**
   * Step 2: content recipes. The archive comes from the linked dump, edits become a kit recipe (kit_content or
   * display, never mod), and every key shows what players will see after all layers.
   */
  const cl = $derived(studio.contentListReport);
  const kind = $derived(cl ? inferRecipeKind(cl.format) : null);
  const rows = $derived(cl ? filterEntries(cl.entries, studio.contentEdits, studio.contentSearch) : []);
  const preview = $derived(studio.recipePreview);
  const merge = $derived(studio.contentMergeReport);
  const summary = $derived(merge ? conflictSummary(merge) : null);
  const member = $derived(cl?.innerPath ?? null);
  const dumpRoot = $derived(studio.dumpLink?.state === 'linked' ? studio.dumpLink.path : null);
  const COLS = '170px minmax(0,1fr) minmax(0,1fr) minmax(0,1.2fr)';

  // The merged value per key from the saved layers, for the open member.
  const finalByKey = $derived.by(() => {
    const out: Record<string, { value: string; by: string; conflict: boolean }> = {};
    if (!merge) return out;
    for (const d of merge.diffs) {
      if (member && !d.target.endsWith(member)) continue;
      out[d.key] = { value: d.after, by: d.recipeId, conflict: false };
    }
    for (const c of merge.conflicts) {
      if (out[c.key]) out[c.key].conflict = true;
    }
    return out;
  });

  // Keep the layer preview fresh while the file and the recipes stay the same.
  $effect(() => {
    void studio.recipePaths.length;
    void studio.featureToggles.length;
    void studio.locale;
    if (!cl || !studio.recipePaths.length) return;
    const t = setTimeout(() => void studio.previewContent(), 150);
    return () => clearTimeout(t);
  });

  async function browse() {
    const base = dumpRoot ? joinPath(dumpRoot, 'romfs') : undefined;
    const p = await pickFile('A content file from your dump', [{ name: 'Content files', extensions: ['msbt', 'byml', 'bgyml', 'sarc', 'szs', 'json', 'ini', 'cfg'] }], base);
    if (p) {
      studio.contentPath = p;
      studio.contentInner = '';
      await studio.inspectContent();
    }
  }

  async function addRecipes() {
    studio.addRecipes(await pickFiles('Content recipes (.toml)', [{ name: 'Content recipes', extensions: ['toml'] }]));
  }

  const layerOptions = KIT_RECIPE_LAYERS.map((l) => ({ value: l.value, label: l.label }));
</script>

<div class="ks-work">
  <section class="ks-left">
    <div class="ks-bar">
      <span class="h3">{cl ? cl.path.split(/[\\/]/).pop() : 'No file open'}</span>
      {#if cl}
        <span class="meta">{cl.format}{cl.wasYaz0 ? ', Yaz0' : ''}{dumpRoot ? ', from the linked dump' : ''}</span>
        {#if member}<Button class="sm" onclick={() => void studio.inspectContent('')}>Back to the archive</Button>{/if}
      {/if}
      <span class="push"></span>
      <Button onclick={browse}>{dumpRoot ? 'Open from the dump' : 'Open a file'}</Button>
    </div>

    {#if cl && cl.archiveMembers.length && !member}
      <TableHead columns="minmax(0,1fr) 120px 120px" labels={['Member', 'Kind', 'Size']} />
      {#each cl.archiveMembers.slice(0, 120) as m (m.name)}
        <button type="button" class="row" style="grid-template-columns:minmax(0,1fr) 120px 120px" onclick={() => void studio.inspectContent(m.name)}>
          <span class="ks-mono13">{m.name}</span><span class="mono meta">{m.format}</span><span class="meta">{formatBytes(m.size)}</span>
        </button>
      {/each}
    {:else if cl && kind}
      <div class="ks-bar">
        <Field aria-label="Filter keys or values" placeholder="Filter keys or values" bind:value={studio.contentSearch} />
        <span class="meta">{rows.length} of {Object.keys(cl.entries).length}, {preview.changedCount} changed</span>
        {#if preview.changedCount}<Button class="sm" onclick={() => studio.resetAllEdits()}>Reset all</Button>{/if}
      </div>
      {#if kind === 'byml'}
        <div class="ks-pad" style="padding-bottom:0">
          <div class="note warn">Parameter values change how the game plays. Kit recipes carry platform integration such as labels and prompts; a gameplay change belongs in a mod.</div>
        </div>
      {/if}
      <TableHead columns={COLS} labels={['Key', 'In the game file', 'Your value', 'What players see']} />
      {#each rows.slice(0, 300) as r (r.key)}
        {@const fin = studio.contentEdits[r.key] !== undefined ? { value: r.current, by: 'you', conflict: false } : finalByKey[r.key]}
        <div class="row" class:on={r.dirty} style="grid-template-columns:{COLS};cursor:default">
          <span class="ks-mono13">{r.key}</span>
          <span class="ks-mono13 mute">{r.original}</span>
          <input class="fld mono" style="height:28px;font-size:13px" aria-label="Value for {r.key}" value={r.current} oninput={(e) => studio.setEntryEdit(r.key, e.currentTarget.value)} />
          <span class="ks-mono13">
            {#if fin}{fin.value} <span class="meta">{fin.by}</span>{#if fin.conflict} <i class="sq warn"></i>{/if}{:else}<span class="mute">{r.original}</span>{/if}
          </span>
        </div>
      {/each}
      {#if rows.length > 300}<div class="ks-pad meta">Showing 300 of {rows.length}. Narrow the filter.</div>{/if}
    {:else if cl}
      <div class="ks-pad note">This file has no entries Kit Studio edits. Open an MSBT, BYML, JSON or INI member.</div>
    {:else}
      <div class="ks-pad">
        <div class="ks-empty">
          <span class="h2">Change what the game says</span>
          <span class="note">Open a message or parameter file {dumpRoot ? 'from the linked dump' : 'from your dump'}. Your changes become a small recipe of changed keys; the game file itself is never copied.</span>
        </div>
      </div>
    {/if}
  </section>

  <aside class="ks-insp">
    <InspectorSection title="Your recipe" meta={preview.changedCount ? `${preview.changedCount} changed` : 'nothing changed'}>
      <div class="two">
        <Field label="Patch id" mono bind:value={studio.draftId} />
        <Field label="Only when" mono placeholder="feature:peanuts_online" bind:value={studio.draftWhen} />
      </div>
      <div class="ks-line">
        <span class="note" style="font-weight:500">Layer</span>
        <Segment options={layerOptions} bind:value={() => studio.draftLayer, (v: RecipeLayer) => (studio.draftLayer = v)} label="Recipe layer" />
      </div>
      <Checkbox bind:checked={studio.draftPinExpect}>Check the original file first (expect_sha256)</Checkbox>
      <pre class="ks-code">{preview.toml || '# Change a value on the left.\n# Only your changed keys are stored.'}</pre>
      <div class="ks-line">
        <Button variant="pri" keys="Ctrl S" disabled={studio.saveBusy || !preview.draft} onclick={() => void studio.saveRecipeToProject()}>{studio.saveBusy ? 'Saving' : 'Save to content/'}</Button>
        {#if studio.lastSavedRecipe}<span class="meta">Saved {studio.lastSavedRecipe.patchId}</span>{/if}
      </div>
    </InspectorSection>

    <InspectorSection title="Layers on the device" meta={summary?.text ?? ''}>
      {#each COMMON_FEATURE_FLAGS as flag (flag)}
        <div class="ks-checkline"><span style="flex:1">Feature <span class="mono">{flag}</span></span><Switch label={flag} on={studio.featureToggles.includes(flag)} onflip={() => studio.toggleFeature(flag)} /></div>
      {/each}
      <div class="ks-checkline"><span style="flex:1">Language</span><Field aria-label="Locale" mono style="width:80px" bind:value={studio.locale} /></div>
      <div class="ks-box">
        {#each studio.recipePaths as p (p)}
          <div class="ks-bl" style="grid-template-columns:minmax(0,1fr) auto"><span class="ks-hash">{p.split(/[\\/]/).slice(-2).join('/')}</span><Button class="sm" onclick={() => studio.removeRecipe(p)}>Remove</Button></div>
        {:else}
          <div class="ks-bn">No saved recipes yet.</div>
        {/each}
      </div>
      <div class="ks-line"><Button onclick={addRecipes}>Add a recipe</Button><span class="meta">Kit recipes only; mods are tested in the Mod editor.</span></div>
      {#if merge}
        {#if merge.conflicts.length}
          {#each merge.conflicts as c (c.target + c.key)}
            <div class="note warn"><span class="mono">{c.key}</span>: {c.winnerRecipeId} overrides {c.loserRecipeId} ("{c.previousValue}" to "{c.newValue}")</div>
          {/each}
        {:else if summary}
          <State fit={summary.tone === 'ok' ? 'ok' : 'off'}>{summary.text}</State>
        {/if}
        {#each merge.skippedRecipes as sk (sk.id + sk.reason)}<span class="meta">{sk.id}: {sk.reason}</span>{/each}
      {/if}
    </InspectorSection>
  </aside>
</div>

<style>
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; }
</style>
