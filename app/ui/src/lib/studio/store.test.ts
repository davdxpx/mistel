import { beforeEach, describe, expect, it, vi } from 'vitest';
import { toasts } from '$lib/toasts.svelte';
import type { StudioBackend } from './types';
import { StudioStore } from './store.svelte';

function makeBackend(over: Partial<StudioBackend> = {}): StudioBackend {
  return {
    targets: vi.fn(async () => [
      { id: 'peanuts', name: 'Peanuts Native Kit', extension: 'pnk', description: 'pnk/1', canExport: true, canVerify: true },
      { id: 'mnmf', name: 'Mistel Native Mod Format', extension: 'mnmf', description: 'mnmf/1', canExport: true, canVerify: true },
      { id: 'mncf', name: 'Mistel Native Cheat Format', extension: 'mncf', description: 'mncf/1', canExport: false, canVerify: true },
    ]),
    verify: vi.fn(async (path) => ({
      ok: true,
      artifactKind: path.endsWith('.mnmf') ? 'mnmf' : 'pnk',
      targetId: path.endsWith('.mnmf') ? 'mnmf' : 'peanuts',
      identity: {
        format: path.endsWith('.mnmf') ? 'mnmf/1' : 'pnk/1',
        id: 'example/mod',
        titleId: '0100000000ABC000',
        name: 'Example Mod',
        version: '1.0.0',
        authors: ['tester'],
        license: 'MIT',
        source: null,
        summary: 'Synthetic test',
      },
      trustTier: 'local_unsigned',
      capabilities: { content_recipes: true },
      details: { kinds: ['text'] },
      warnings: [],
      errors: [],
    })),
    exportProject: vi.fn(async (target, projectDir, outputPath, dryRun) => ({
      ok: true,
      targetId: target,
      extension: target === 'mnmf' ? 'mnmf' : 'pnk',
      projectFormat: 'mistel-project/1',
      projectDir,
      outputPath,
      dryRun,
      written: !dryRun,
      signed: false,
      archiveBytes: 2048,
      entryCount: 3,
      verifyReport: {
        ok: true,
        artifactKind: target === 'mnmf' ? 'mnmf' : 'pnk',
        targetId: target,
        identity: {
          format: target === 'mnmf' ? 'mnmf/1' : 'pnk/1',
          id: 'example/mod',
          titleId: '0100000000ABC000',
          name: 'Example Mod',
          version: '1.0.0',
          authors: [],
          license: null,
          source: null,
          summary: null,
        },
        trustTier: 'local_unsigned',
        capabilities: {},
        details: {},
        warnings: [],
        errors: [],
      },
      details: {},
    })),
    diff: vi.fn(async () => ({
      oldId: 'example/kit',
      newId: 'example/kit',
      oldTitleId: '0100000000ABC000',
      newTitleId: '0100000000ABC000',
      sameGame: true,
      oldVersion: '1.0.0',
      newVersion: '1.0.1',
      versionChanged: true,
      metadataChanged: false,
      impact: 'content',
      changes: [{ module: 'content', kind: 'modified', impact: 'content', oldSha256: 'aa', newSha256: 'bb' }],
      addedModules: [],
      removedModules: [],
      modifiedModules: ['content'],
    })),
    contentList: vi.fn(async (path, inner) => {
      const entries: Record<string, string> = inner ? { '1042': 'Online Play' } : {};
      return {
        path,
        innerPath: inner,
        format: inner ? 'msbt' : 'szs+sarc',
        wasYaz0: true,
        endian: 'little',
        sha256: '0123',
        entryCount: 1,
        entries,
        archiveMembers: inner ? [] : [{ name: 'Common.msbt', size: 128, format: 'msbt' }],
      };
    }),
    contentPreview: vi.fn(async () => ({
      ok: true,
      format: 'szs+sarc',
      wasYaz0: true,
      inputSha256: 'aa',
      outputSha256: 'bb',
      changed: true,
      appliedRecipes: [{ id: 'online', source: 'online.toml', layer: 'kit_content', kind: 'msbt', target: 'Common.szs!Common.msbt', entryCount: 1 }],
      skippedRecipes: [],
      diffs: [{ target: 'Common.msbt', key: '1042', recipeId: 'online', before: 'Online Play', after: 'Peanuts Online' }],
      conflicts: [],
      warnings: [],
    })),
    contentApply: vi.fn(async (input, output) => ({
      inputPath: input,
      outputPath: output,
      written: true,
      outputBytes: 512,
      merge: {
        ok: true,
        format: 'szs+sarc',
        wasYaz0: true,
        inputSha256: 'aa',
        outputSha256: 'bb',
        changed: true,
        appliedRecipes: [{ id: 'online', source: 'online.toml', layer: 'kit_content', kind: 'msbt', target: 'Common.szs!Common.msbt', entryCount: 1 }],
        skippedRecipes: [],
        diffs: [{ target: 'Common.msbt', key: '1042', recipeId: 'online', before: 'Online Play', after: 'Peanuts Online' }],
        conflicts: [],
        warnings: [],
      },
    })),
    contentSaveRecipe: vi.fn(async (outputPath, draft) => ({
      ok: true,
      outputPath,
      patchId: draft.id,
      entryCount: Object.keys(draft.entries).length,
      bytes: 180,
      sha256: 'c'.repeat(64),
      toml: 'format = "mistel-content-patch/1"\n',
    })),
    displayPlan: vi.fn(async (_screen, aspect, mode) => ({
      ok: true,
      grade: 'full',
      respectSafeInsets: true,
      safeAreaMarginPct: 1.5,
      targetSpec: aspect,
      inputInsets: { left: 0.02, top: 0, right: 0.02, bottom: 0 },
      resolution: {
        mode,
        strategy: 'hor_plus_vert_plus',
        baseWidth: mode === 'docked' ? 1920 : 1280,
        baseHeight: mode === 'docked' ? 1080 : 720,
        align: 8,
        width: mode === 'docked' ? 2400 : 1600,
        height: mode === 'docked' ? 1080 : 720,
        requestedAspect: 2.2222,
        effectiveAspect: 2.2222,
        actualAspect: 2.2222,
        orientation: 'wider_hor_plus',
        clamped: false,
        fallbackTo169: false,
        aspectScaleX: 1.25,
        aspectScaleY: 0.8,
        anchor: null,
      },
      camera: {
        fovMode: 'maintain_y_fov',
        unconstrainAspect: true,
        aspectScaleX: 1.25,
        aspectScaleY: 0.8,
        movie: {
          mode: 'aspect_fit',
          fitKind: 'pillarbox',
          pixels: { x: 160, y: 0, w: 1280, h: 720 },
          normalized: { x: 0.1, y: 0, w: 0.8, h: 1 },
        },
      },
      ui: null,
      warnings: [],
    })),
    ...over,
  };
}

beforeEach(() => {
  toasts.list.splice(0);
});

describe('StudioStore', () => {
  it('loads targets from backend and defaults exportTarget to the first exportable target', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    await s.loadTargets();
    expect(s.targets).toHaveLength(3);
    expect(s.exportTarget).toBe('peanuts');
  });

  it('verifies .mnmf and .pnk artifacts and surfaces backend errors cleanly', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    s.verifyPath = 'mods/sample.mnmf';
    const rep = await s.verify();
    expect(rep?.artifactKind).toBe('mnmf');
    expect(api.verify).toHaveBeenCalledWith('mods/sample.mnmf', null, null);

    const bad = new StudioStore(makeBackend({ verify: vi.fn(async () => { throw { message: 'bad archive' }; }) }));
    bad.verifyPath = 'broken.pnk';
    expect(await bad.verify()).toBeNull();
    expect(bad.verifyError).toBe('bad archive');
  });

  it('supports dry-run and real export across targets and validates required fields', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    await s.loadTargets();
    s.projectDir = 'projects/universal';
    s.exportTarget = 'mnmf';

    const dry = await s.exportProject(true);
    expect(dry?.written).toBe(false);
    expect(dry?.targetId).toBe('mnmf');
    expect(toasts.list.at(-1)?.text).toContain('.mnmf');

    // Non-dry-run requires outputPath
    expect(await s.exportProject(false)).toBeNull();
    expect(s.exportError).toContain('output');

    s.exportOutput = 'dist/universal.mnmf';
    const written = await s.exportProject(false);
    expect(written?.written).toBe(true);
    expect(api.exportProject).toHaveBeenLastCalledWith('mnmf', 'projects/universal', 'dist/universal.mnmf', false);
  });

  it('diffs two .pnk files and inspects/previews/applies content recipes', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    s.diffOldPath = 'v1.pnk';
    s.diffNewPath = 'v2.pnk';
    const d = await s.diff();
    expect(d?.impact).toBe('content');

    s.contentPath = 'dump/Common.szs';
    await s.inspectContent();
    expect(s.contentListReport?.archiveMembers).toHaveLength(1);
    await s.inspectContent('Common.msbt');
    expect(s.contentListReport?.entries['1042']).toBe('Online Play');

    s.addRecipes(['recipes/online.toml', 'recipes/online.toml']);
    expect(s.recipePaths).toEqual(['recipes/online.toml']);
    s.toggleFeature('peanuts_online');
    s.featuresInput = 'hd_ui';
    await s.previewContent();
    expect(api.contentPreview).toHaveBeenCalledWith(
      'dump/Common.szs',
      ['recipes/online.toml'],
      ['peanuts_online', 'hd_ui'],
      'en',
    );
    expect(s.contentMergeReport?.diffs).toHaveLength(1);

    s.contentOutput = 'overlay/Common.szs';
    await s.applyContent();
    expect(s.contentApplyReport?.written).toBe(true);
  });

  it('computes display plans with aspect presets, mode, and safe insets', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    s.screenTomlPath = 'proj/display/screen.toml';
    s.aspect = '20:9';
    s.displayMode = 'docked';
    s.insetsText = '0.02,0,0.02,0';

    const plan = await s.planDisplay();
    expect(plan?.resolution.width).toBe(2400);
    expect(api.displayPlan).toHaveBeenCalledWith(
      'proj/display/screen.toml',
      '20:9',
      'docked',
      '0.02,0,0.02,0',
      null,
      null,
    );

    s.displayBlytPath = 'dump/Hud.szs!blyt/HudMain.bflyt';
    await s.planDisplay();
    expect(api.displayPlan).toHaveBeenLastCalledWith(
      'proj/display/screen.toml',
      '20:9',
      'docked',
      '0.02,0,0.02,0',
      null,
      'dump/Hud.szs!blyt/HudMain.bflyt',
    );

    s.panesJsonPath = 'panes.json';
    expect(await s.planDisplay()).toBeNull();
    expect(s.displayError).toContain('not both');
  });

  it('tracks inline edits, resets entries, saves recipes, and auto-adds them to preview recipes', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    s.contentPath = 'dump/Common.szs';
    await s.inspectContent('Common.msbt');

    s.setEntryEdit('1042', 'Peanuts Online');
    expect(s.contentEdits['1042']).toBe('Peanuts Online');
    expect(s.recipePreview.changedCount).toBe(1);

    // Setting back to original clears dirty state cleanly.
    s.setEntryEdit('1042', 'Online Play');
    expect(s.contentEdits).toEqual({});

    s.setEntryEdit('1042', 'Peanuts Online');
    s.resetEntryEdit('1042');
    expect(s.contentEdits).toEqual({});

    s.setEntryEdit('1042', 'Peanuts Online');
    s.draftId = 'online-labels';
    s.draftWhen = 'feature:peanuts_online';
    const saved = await s.saveContentRecipe('recipes/online.toml');
    expect(saved?.ok).toBe(true);
    expect(api.contentSaveRecipe).toHaveBeenCalledWith(
      'recipes/online.toml',
      expect.objectContaining({
        id: 'online-labels',
        layer: 'kit_content',
        when: 'feature:peanuts_online',
        kind: 'msbt',
        entries: { '1042': 'Peanuts Online' },
      }),
      'dump/Common.szs',
    );
    expect(s.recipePaths).toContain('recipes/online.toml');
  });

  it('ignores stale verify responses when a newer request finishes first', async () => {
    let finishFirst: (v: Awaited<ReturnType<StudioBackend['verify']>>) => void = () => {};
    const slow = new Promise<Awaited<ReturnType<StudioBackend['verify']>>>((r) => (finishFirst = r));
    let n = 0;
    const api = makeBackend({
      verify: vi.fn((path) =>
        ++n === 1
          ? slow
          : Promise.resolve({
              ok: true,
              artifactKind: 'mnmf',
              targetId: 'mnmf',
              identity: { format: 'mnmf/1', id: path, titleId: null, name: 'Second', version: null, authors: [], license: null, source: null, summary: null },
              trustTier: 'local_unsigned',
              capabilities: {},
              details: {},
              warnings: [],
              errors: [],
            }),
      ),
    });
    const s = new StudioStore(api);
    s.verifyPath = 'first.pnk';
    const p1 = s.verify();
    s.verifyPath = 'second.mnmf';
    await s.verify();
    finishFirst({
      ok: true,
      artifactKind: 'pnk',
      targetId: 'peanuts',
      identity: { format: 'pnk/1', id: 'first', titleId: null, name: 'First', version: null, authors: [], license: null, source: null, summary: null },
      trustTier: 'local_unsigned',
      capabilities: {},
      details: {},
      warnings: [],
      errors: [],
    });
    await p1;
    expect(s.verifyReport?.identity.name).toBe('Second');
  });
});
