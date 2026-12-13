import { beforeEach, describe, expect, it, vi } from 'vitest';
import { toasts } from '$lib/toasts.svelte';
import type { StudioBackend } from './types';
import { StudioStore } from './store.svelte';

function makeBackend(over: Partial<StudioBackend> = {}): StudioBackend {
  return {
    targets: vi.fn(async () => [
      { id: 'peanuts', name: 'Peanuts Native Kit', extension: 'pnk', domain: 'kit', description: 'pnk/1', canExport: true, canVerify: true },
      { id: 'mnmf', name: 'Mistel Native Mod Format', extension: 'mnmf', domain: 'mod', description: 'mnmf/1', canExport: true, canVerify: true },
      { id: 'mncf', name: 'Mistel Native Cheat Format', extension: 'mncf', domain: 'cheat', description: 'mncf/1', canExport: false, canVerify: true },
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
    exportSignedProject: vi.fn(async (target, projectDir, outputPath, _keyId, dryRun, certPath) => ({
      ok: true,
      targetId: target,
      extension: 'pnk',
      projectFormat: 'mistel-project/1',
      projectDir,
      outputPath,
      dryRun,
      written: !dryRun,
      signed: true,
      archiveBytes: 2300,
      entryCount: 4,
      verifyReport: {
        ok: true,
        artifactKind: 'pnk',
        targetId: target,
        identity: {
          format: 'pnk/1',
          id: 'peanuts/0100000000abc000',
          titleId: '0100000000ABC000',
          name: 'Example Kit',
          version: '1.0.0',
          authors: [],
          license: null,
          source: null,
          summary: null,
        },
        trustTier: certPath ? 'official' : 'trusted_creator',
        capabilities: {},
        details: {},
        warnings: [],
        errors: [],
      },
      details: {},
    })),
    inspectCert: vi.fn(async () => ({
      present: true,
      format: 'pnk-cert/1',
      delegatedKeyId: 'key-1',
      delegatedPubkeyHex: 'abcd',
      role: 'official_catalog',
      scopeTitleIds: ['0100000000ABC000'],
      validFrom: '2026-01-01',
      expiresAt: '2027-01-01',
      signedByRootKeyId: 'root-1',
      rootTrusted: true,
      revoked: false,
      dateValid: true,
      validAtDate: '2026-12-13',
      errors: [],
    })),
    compileProfile: vi.fn(async (projectDir, outputPath) => ({
      ok: true,
      runtimePath: `${projectDir}/profile/runtime.toml`,
      outputPath: outputPath ?? null,
      written: Boolean(outputPath),
      byteLen: 128,
      sha256: 'f'.repeat(64),
      magic: 'PNPF',
      formatVersion: 1,
      engineFamily: 'ue4',
      memMode: 'standard',
      spinBudgetUs: 500,
      driverOverrideCount: 1,
      legacyEnvCount: 0,
    })),
    openProject: vi.fn(async (projectDir) => {
      const sep = projectDir.includes('\\') && !projectDir.includes('/') ? '\\' : '/';
      return {
        projectDir,
        manifestPath: `${projectDir}${sep}mistel.toml`,
        sourceFormat: 'mistel-project/1',
        id: 'peanuts/0100000000abc000',
        titleId: '0100000000ABC000',
        name: 'Opened Kit',
        version: '1.0.2',
        engine: 'ue4',
        romfsMarker: 'Example/Content/Paks/Example-Switch.pak',
        builds: ['1.0.2'],
        hasDisplayConfig: true,
        displayConfigPath: `${projectDir}${sep}display${sep}screen.toml`,
        seedsDir: `${projectDir}${sep}seeds`,
        contentRecipes: [`${projectDir}${sep}content${sep}online.toml`],
      };
    }),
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
    dumpInspect: vi.fn(async (dumpDir) => ({
      path: dumpDir,
      titleId: '0100000000ABC000',
      mainBuildIdShort: 'A1B2C3D4E5F60718',
      mainBuildId16: 'A1B2C3D4E5F6071899AABBCCDDEEFF00',
      mainBuildId32: null,
      exefsPresent: true,
      modules: [
        {
          name: 'main',
          size: 1024,
          isNso: true,
          headerValid: true,
          uncompressed: false,
          flags: 0x3f,
          buildIdShort: 'A1B2C3D4E5F60718',
          buildId16: 'A1B2C3D4E5F6071899AABBCCDDEEFF00',
          buildId32: null,
          issues: [],
        },
      ],
      romfs: {
        present: true,
        fileCount: 4,
        dirCount: 2,
        totalBytes: 2048,
        truncated: false,
        engineHint: 'ue4',
        markers: ['Example/Content/Paks/Example-Switch.pak'],
        sampleFiles: [],
      },
      warnings: [],
    })),
    initProject: vi.fn(async (_dumpDir, projectDir, _name, targets) => ({
      ok: true,
      projectDir,
      manifestPath: `${projectDir}/mistel.toml`,
      titleId: '0100000000ABC000',
      builds: ['1.0.0'],
      targets,
      createdFiles: ['mistel.toml', 'compat.toml', 'display/screen.toml'],
      warnings: [],
    })),
    adbStatus: vi.fn(async () => ({
      found: true,
      path: '/data/platform-tools/adb',
      managed: true,
      looked: [],
    })),
    labDiscover: vi.fn(async () => ({
      adb: { found: true, path: '/data/platform-tools/adb', managed: true, looked: [] },
      targets: [
        {
          id: 'android-adb:SER1:dev.nxnative.android.test.peanuts',
          kind: 'android-adb' as const,
          label: 'AYN Thor (Test)',
          target: 'dev.nxnative.android.test.peanuts',
          serial: 'SER1',
          arch: 'arm64-v8a',
          usable: true,
          reason: null,
          saveIsolation: { envVar: 'DM_SAVE', strategy: 'dm-save-copy', isolated: true, savePathHint: 'files/saves-mistel/0100000000ABC000' },
          metadata: {},
        },
        {
          id: 'android-adb:SER1:dev.nxnative.android.peanuts',
          kind: 'android-adb' as const,
          label: 'AYN Thor (Release)',
          target: 'dev.nxnative.android.peanuts',
          serial: 'SER1',
          arch: 'arm64-v8a',
          usable: false,
          reason: 'Refusing release package',
          saveIsolation: { envVar: 'DM_SAVE', strategy: 'dm-save-copy', isolated: true, savePathHint: null },
          metadata: {},
        },
      ],
      diagnostics: [],
    })),
    labValidateTarget: vi.fn(async (_adb, targetId) => {
      if (targetId.endsWith('dev.nxnative.android.peanuts')) {
        throw { message: 'refusing release package dev.nxnative.android.peanuts' };
      }
      return {
        targetId,
        kind: 'android-adb' as const,
        allowed: true,
        saveIsolation: { envVar: 'DM_SAVE', strategy: 'dm-save-copy', isolated: true, savePathHint: 'files/saves-mistel' },
        note: 'Verified test build target',
      };
    }),
    labPush: vi.fn(async (_adb, targetId, artifactPath, dryRun) => ({
      ok: true,
      targetId,
      kind: 'android-adb' as const,
      artifactPath,
      artifactKind: 'pnk',
      sha256: 'd'.repeat(64),
      bytes: 4096,
      destination: '/data/local/tmp/sample.pnk',
      dryRun,
      pushed: !dryRun,
      saveIsolation: { envVar: 'DM_SAVE', strategy: 'dm-save-copy', isolated: true, savePathHint: 'files/saves-mistel' },
      note: 'Isolated test stage',
    })),
    labPullSeeds: vi.fn(async (_adb, targetId, titleId, outDir, dryRun) => ({
      ok: true,
      targetId,
      kind: 'android-adb' as const,
      titleId,
      outDir,
      dryRun,
      files: [{ name: 'turnip.seed', remotePath: '/sdcard/turnip.seed', localPath: `${outDir}/turnip.seed`, sha256: 'e'.repeat(64), bytes: 512, status: dryRun ? 'planned' : 'pulled' }],
      pulledCount: dryRun ? 0 : 1,
      skippedCount: 0,
      note: 'Seeds ready',
    })),
    labSmoke: vi.fn(async (_adb, targetId, titleId, aspects, seconds, _outDir, dryRun) => ({
      ok: true,
      targetId,
      titleId,
      dryRun,
      saveIsolated: true,
      envRestored: true,
      runs: aspects.map((aspect: string) => ({
        aspect,
        started: !dryRun,
        stopped: !dryRun,
        durationSecs: seconds ?? 20,
        fpsSamples: dryRun ? [] : [60.0],
        fpsAvg: dryRun ? null : 60.0,
        fpsP1: dryRun ? null : 58.5,
        missingShaders: [],
        errorLines: [],
        screenshotPath: null,
        logExcerpt: [],
      })),
      plannedCommands: ['adb -s SER1 shell am start ...'],
      warnings: [],
    })),
    dumpLinkSet: vi.fn(async (projectDir, dumpDir) => ({
      projectDir,
      manifestPath: `${projectDir}/mistel.toml`,
      sourceFormat: 'mistel-project/1',
      id: 'mistel/0100000000abc000',
      titleId: '0100000000ABC000',
      name: 'Opened Kit',
      version: '1.0.2',
      engine: 'ue4',
      romfsMarker: null,
      builds: ['1.0.2'],
      hasDisplayConfig: true,
      displayConfigPath: `${projectDir}/display/screen.toml`,
      seedsDir: `${projectDir}/seeds`,
      contentRecipes: [],
      dump: { state: 'linked' as const, path: dumpDir, titleId: '0100000000ABC000', mainBuild: 'A1B2C3D4', matchedVersion: '1.0.2', problem: null },
    })),
    dumpLinkClear: vi.fn(async (projectDir) => ({
      projectDir,
      manifestPath: `${projectDir}/mistel.toml`,
      sourceFormat: 'mistel-project/1',
      id: 'mistel/0100000000abc000',
      titleId: '0100000000ABC000',
      name: 'Opened Kit',
      version: '1.0.2',
      engine: 'ue4',
      romfsMarker: null,
      builds: ['1.0.2'],
      hasDisplayConfig: true,
      displayConfigPath: null,
      seedsDir: `${projectDir}/seeds`,
      contentRecipes: [],
      dump: { state: 'unlinked' as const, path: null, titleId: null, mainBuild: null, matchedVersion: null, problem: null },
    })),
    readImage: vi.fn(async (path) => `data:image/png;base64,${path.length}`),
    compatAddReport: vi.fn(async () => 'format = "pnk-compat/1"\n'),
    runtimeLoad: vi.fn(async () => ({
      present: true,
      engineFamily: 'ue4',
      enginePreset: 'ue4_v1',
      memMode: 'standard',
      appPoolBytes: null,
      heapSizeBytes: null,
      stackSizeKb: null,
      spinBudgetUs: 500,
      policiesGpu: { tex_residency: 'balanced' },
      policiesNvn: {},
      policiesHost: {},
      policiesPower: {},
      driverOverrides: { turnip: { pso_prewarm: 'true' } },
      legacyEnv: {},
      engineBaseline: 14,
      engineHolds: [{ gate: 'audio_pacing', reason: 'Wait for tick' }],
    })),
    runtimeSave: vi.fn(async (projectDir, _config) => ({
      ok: true,
      runtimePath: `${projectDir}/profile/runtime.toml`,
      manifestPath: `${projectDir}/mistel.toml`,
      manifestUpdated: true,
      toml: 'format = "pnk-runtime/1"\nengine_family = "ue4"\n',
    })),
    patchesCheck: vi.fn(async (_projectDir, dumpDir) => ({
      present: true,
      valid: true,
      parseError: null,
      typedOpCount: 1,
      rawCutCount: 0,
      dumpChecked: dumpDir !== null,
      matchedCount: dumpDir ? 1 : 0,
      failedCount: 0,
      items: [
        {
          id: 'ok-offset',
          kind: 'op',
          opName: 'fps_interval',
          module: 'main',
          siteDesc: '0x0',
          resolvedOffset: dumpDir ? 0 : null,
          status: dumpDir ? 'ok' : 'no_dump',
          expectedHex: '1F 20 03 D5',
          actualHex: dumpDir ? '1F 20 03 D5' : null,
          detail: dumpDir ? 'Matched expect bytes at 0x0.' : 'Link a game dump to verify expect bytes.',
        },
      ],
      rawToml: 'format = "patch-ops/1"\n',
    })),
    patchesSave: vi.fn(async (_projectDir, tomlText, dumpDir) => ({
      present: true,
      valid: true,
      parseError: null,
      typedOpCount: 1,
      rawCutCount: 0,
      dumpChecked: dumpDir !== null,
      matchedCount: dumpDir ? 1 : 0,
      failedCount: 0,
      items: [],
      rawToml: tomlText,
    })),
    recompEnvGet: vi.fn(async () => ({
      activeEngine: 'peanuts',
      peanutsRepo: 'peanuts-native',
      prodKeys: 'prod.keys',
      firmware: 'firmware',
      python: 'python',
      nximportCli: 'nximport_cli',
      workRoot: 'work/demo',
      engines: { peanuts: 'peanuts-native' },
    })),
    recompEnvSet: vi.fn(async (env) => env),
    recompEngines: vi.fn(async () => [
      {
        id: 'peanuts',
        name: 'Peanuts Native',
        format: 'pnk',
        status: 'supported',
        summary: 'Switch AArch64 native runtime for Android handhelds (.pnk)',
        officialRepo: 'https://github.com/igawa6/peanuts-native.git',
        defaultBranch: 'dev',
        connected: true,
        active: true,
        localPath: 'peanuts-native',
        managedDefaultPath: 'engines/peanuts',
      },
      {
        id: 'pc-native',
        name: 'PC Native Recomp',
        format: 'pnk',
        status: 'planned',
        summary: 'Desktop native recomp target sharing Mistel projects (planned)',
        officialRepo: null,
        defaultBranch: null,
        connected: false,
        active: false,
        localPath: null,
        managedDefaultPath: 'engines/pc-native',
      },
    ]),
    recompConnectEngine: vi.fn(async (opts) => ({
      ok: true,
      engineId: opts.engineId,
      action: opts.localPath ? 'linked_local' : 'cloned_repo',
      repoPath: opts.localPath ?? `engines/${opts.engineId}`,
      repoUrl: opts.localPath ? null : 'https://github.com/igawa6/peanuts-native.git',
      branch: opts.localPath ? null : 'dev',
      active: opts.setActive ?? true,
      dryRun: Boolean(opts.dryRun),
      plannedCommands: opts.localPath ? [] : ['git clone --branch dev --depth 1 ...'],
      logTail: [],
    })),
    toolchainStatus: vi.fn(async () => ({
      ready: true,
      micromambaInstalled: true,
      envInstalled: true,
      gitPath: 'toolchain/env/git',
      pythonPath: 'toolchain/env/python',
      cmakePath: 'toolchain/env/cmake',
      gccPath: 'toolchain/env/gcc',
      importerPath: 'toolchain/bin/nximport_cli',
      engineConnected: true,
      keysConfigured: true,
      toolchainDir: 'toolchain',
      workRoot: 'work/demo',
    })),
    toolchainInstall: vi.fn(async () => ({
      ok: true,
      status: {
        ready: true,
        micromambaInstalled: true,
        envInstalled: true,
        gitPath: 'toolchain/env/git',
        pythonPath: 'toolchain/env/python',
        cmakePath: 'toolchain/env/cmake',
        gccPath: 'toolchain/env/gcc',
        importerPath: 'toolchain/bin/nximport_cli',
        engineConnected: true,
        keysConfigured: true,
        toolchainDir: 'toolchain',
        workRoot: 'work/demo',
      },
      warnings: [],
    })),
    toolchainCancel: vi.fn(async () => false),
    recompDoctor: vi.fn(async () => ({
      readyForIngest: true,
      readyForSurvey: true,
      readyForPack: true,
      readyForDiagnose: true,
      hasTitleKeysBeside: false,
      items: [],
      warnings: [],
    })),
    recompBuildImporter: vi.fn(async (opts) => ({
      ok: true,
      dryRun: opts.dryRun,
      generator: 'MinGW Makefiles',
      buildDir: opts.buildDir ?? 'peanuts-native/peanuts/.build/nximport',
      binaryPath: opts.dryRun ? null : 'peanuts-native/peanuts/.build/nximport/nximport_cli.exe',
      plannedCommands: ['cmake -G "MinGW Makefiles" ...', 'cmake --build ...'],
      notes: [],
      warnings: [],
    })),
    recompProbe: vi.fn(async () => ({
      ok: true,
      totalEntries: 2,
      groups: [
        {
          appId: '0100000000ABC000',
          name: 'Example Quest',
          hasBase: true,
          latestUpdateVersion: 262144,
          dlcCount: 0,
          entries: [],
        },
      ],
      rawOutput: '',
      warnings: [],
    })),
    recompIngest: vi.fn(async (opts) => ({
      ok: true,
      dryRun: opts.dryRun,
      baseTitleId: '0100000000ABC000',
      nupPath: `${opts.outDir}/0100000000ABC000.nup`,
      exefsDir: `${opts.outDir}/exefs`,
      firmwareFontsDir: `${opts.outDir}/firmware-fonts`,
      extractedModules: opts.dryRun ? [] : ['main'],
      mainBuildId16: opts.dryRun ? null : 'A1B2C3D4E5F6071899AABBCCDDEEFF00',
      dumpReport: null,
      plannedCommands: ['nximport_cli nup ...'],
      notes: [],
      warnings: [],
    })),
    recompSurvey: vi.fn(async () => ({
      ok: true,
      dryRun: true,
      exefsDir: 'work/demo/exefs',
      summaryJsonPath: null,
      insnCounts: { svc: 12 },
      symsSummary: [],
      loaderSummary: [],
      profileGuessLines: [],
      checklist: [],
      plannedCommands: ['python insn_census.py ...'],
      warnings: [],
    })),
    recompPack: vi.fn(async () => ({
      ok: true,
      dryRun: true,
      exitCode: 0,
      packPath: null,
      plannedCommands: ['python peanuts_build.py ...'],
      redLines: [],
      logTail: [],
    })),
    recompPortUpdate: vi.fn(async (opts) => ({
      ok: true,
      dryRun: opts.dryRun,
      oldBuildId16: '11111111111111111111111111111111',
      newBuildId16: 'ABCDEF01234567891020304050607080',
      portedItems: [
        {
          id: 'fps-interval',
          kind: 'op',
          oldOffset: 0x1040,
          newOffset: opts.dryRun ? null : 0x1080,
          method: opts.dryRun ? 'planned' : 'exact',
          detail: opts.dryRun ? 'Planned mapping' : 'code exact',
        },
      ],
      patchesAfter: {
        present: true,
        valid: true,
        parseError: null,
        typedOpCount: 1,
        rawCutCount: 0,
        dumpChecked: true,
        matchedCount: 1,
        failedCount: 0,
        items: [],
        rawToml: 'format = "patch-ops/1"\n',
      },
      buildTomlSnippet: `[builds."${opts.versionLabel ?? 'next'}"]\nmain = "ABCDEF01234567891020304050607080"\nstatus = "untested"\nshaders = "base"\n`,
      plannedCommands: ['python nso.py ...', 'python nso_fnmap.py ...'],
      warnings: [],
    })),
    recompDiagnose: vi.fn(async () => ({
      ok: true,
      stageNumber: 8,
      stageName: 'present',
      verdictKind: 'normal_exit',
      verdictLabel: 'ran and exited normally',
      verdictSentence: null,
      verdictRule: null,
      verdictCause: null,
      verdictDoc: null,
      crashText: null,
      firstGameFrame: null,
      symptoms: [],
      errorGroupCount: 0,
      recommendedActions: [],
      digest: {},
    })),
    recompNext: vi.fn(async () => ({
      currentStage: '02_ingest',
      nextCommand: 'mistel-cli recomp ingest ...',
      nextMcpTool: 'recomp.ingest',
      stages: [],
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
    expect(api.verify).toHaveBeenCalledWith('mods/sample.mnmf', null, null, null, null, null);

    s.verifyPath = 'kits/sample.pnk';
    s.verifyRootKey = 'root.pub';
    s.verifyRevoked = 'revoked.toml';
    s.verifyDate = '2026-12-13';
    await s.verify();
    expect(api.verify).toHaveBeenLastCalledWith('kits/sample.pnk', null, null, 'root.pub', 'revoked.toml', '2026-12-13');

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

  it('inspects a dump, initializes or opens a project, and shares context across all tabs', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    expect(s.subView).toBe('recomp');
    expect(s.rehearseMode).toBe(true);

    s.initDumpDir = 'D:\\dumps\\0100000000ABC000';
    const dump = await s.inspectDump();
    expect(dump?.titleId).toBe('0100000000ABC000');
    expect(s.labTitleId).toBe('0100000000ABC000');

    s.initProjectDir = 'D:\\projects\\demo';
    s.initVersion = '1.0.2';
    const init = await s.initProject();
    expect(init?.ok).toBe(true);
    expect(s.projectDir).toBe('D:\\projects\\demo');
    expect(s.activeProject?.name).toBe('Opened Kit');
    expect(s.verifyDump).toBe('D:\\dumps\\0100000000ABC000');
    expect(s.screenTomlPath).toBe('D:\\projects\\demo\\display\\screen.toml');
    expect(s.labSeedsOut).toBe('D:\\projects\\demo\\seeds');
    expect(s.recipePaths).toContain('D:\\projects\\demo\\content\\online.toml');

    await s.loadTargets();
    expect(s.exportTarget).toBe('peanuts');
    s.exportKeyId = 'abc12345';
    s.exportOutput = 'dist/signed.pnk';
    const signed = await s.exportSignedProject(false);
    expect(signed?.signed).toBe(true);
    expect(signed?.verifyReport.trustTier).toBe('trusted_creator');

    s.sendArtifactToLab('dist/demo.pnk');
    expect(s.labArtifactPath).toBe('dist/demo.pnk');
    expect(s.subView).toBe('lab');
  });

  it('discovers ADB/lab targets, enforces release guard, and uses unified rehearseMode', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    await s.discoverLab('/managed/adb');
    expect(s.labAdb?.managed).toBe(true);
    expect(s.labSelectedTargetId).toBe('android-adb:SER1:dev.nxnative.android.test.peanuts');
    expect(s.labValidation?.allowed).toBe(true);

    // Selecting release package triggers backend refusal cleanly without crashing.
    await s.selectLabTarget('android-adb:SER1:dev.nxnative.android.peanuts', '/managed/adb');
    expect(s.labValidation).toBeNull();
    expect(s.labValidationError).toContain('dev.nxnative.android.peanuts');

    // Switch back to usable test build and execute push, smoke, and seed pull.
    await s.selectLabTarget('android-adb:SER1:dev.nxnative.android.test.peanuts', '/managed/adb');
    s.labArtifactPath = 'demo.pnk';
    s.labTitleId = '0100000000ABC000';
    s.labSeedsOut = 'proj/seeds';

    const pushRep = await s.pushLabArtifact('/managed/adb');
    expect(pushRep?.ok).toBe(true);
    expect(pushRep?.dryRun).toBe(true);

    s.rehearseMode = false;
    s.labSmokeSeconds = '25';
    const smokeRep = await s.runLabSmoke('/managed/adb');
    expect(smokeRep?.saveIsolated).toBe(true);
    expect(smokeRep?.runs[0].fpsAvg).toBe(60.0);

    const pullRep = await s.pullLabSeeds('/managed/adb');
    expect(pullRep?.files[0].name).toBe('turnip.seed');
  });
});

describe('Kit Studio next steps', () => {
  beforeEach(() => {
    toasts.list = [];
  });

  it('shows a coded core error as a problem in its step and clears it on success', async () => {
    const coded = {
      kind: 'coded',
      code: 'recipe.unknown_layer',
      message: 'content/x.toml: unknown layer mod_content',
      problem: {
        code: 'recipe.unknown_layer',
        title: 'A recipe has an unknown layer',
        fix: 'Use kit_content or display.',
        actions: [{ id: 'open_recipe', label: 'Open the recipe' }],
        severity: 'blocker',
        step: 'export',
        detail: 'content/x.toml: unknown layer mod_content',
      },
    };
    let fail = true;
    const api = makeBackend({
      exportProject: vi.fn(async () => {
        if (fail) throw coded;
        return (await makeBackend().exportProject('peanuts', 'proj', 'out.pnk', true));
      }),
    });
    const s = new StudioStore(api);
    s.projectDir = 'proj';
    s.exportTarget = 'peanuts';
    await s.exportKit(true);
    expect(s.problems.export?.code).toBe('recipe.unknown_layer');
    expect(s.problems.export?.actions[0].id).toBe('open_recipe');
    expect(s.problemCount).toBe(1);
    fail = false;
    await s.exportKit(true);
    expect(s.problems.export).toBeUndefined();
  });

  it('asks once per session before the first signed export and never for a check', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    s.projectDir = 'proj';
    s.exportTarget = 'peanuts';
    s.exportOutput = 'out.pnk';
    s.exportKeyId = 'key-1';
    await s.exportKit(true);
    expect(s.pendingConfirm).toBeNull();
    expect(api.exportSignedProject).toHaveBeenCalledWith('peanuts', 'proj', 'out.pnk', 'key-1', true, null);

    await s.exportKit(false);
    expect(s.pendingConfirm).toBe('sign');
    expect(api.exportSignedProject).toHaveBeenCalledTimes(1);
    await s.answerConfirm(true);
    expect(api.exportSignedProject).toHaveBeenLastCalledWith('peanuts', 'proj', 'out.pnk', 'key-1', false, null);
    await s.exportKit(false);
    expect(s.pendingConfirm).toBeNull();
    expect(api.exportSignedProject).toHaveBeenCalledTimes(3);
  });

  it('goes live only after one confirmation and cancel keeps rehearse', async () => {
    const s = new StudioStore(makeBackend());
    s.setLive(true);
    expect(s.pendingConfirm).toBe('live');
    await s.answerConfirm(false);
    expect(s.rehearseMode).toBe(true);
    s.setLive(true);
    await s.answerConfirm(true);
    expect(s.rehearseMode).toBe(false);
    s.setLive(false);
    s.setLive(true);
    expect(s.pendingConfirm).toBeNull();
    expect(s.rehearseMode).toBe(false);
  });

  it('links a dump to the open project and fills the dump-reading steps from it', async () => {
    const s = new StudioStore(makeBackend());
    await s.openProject('proj');
    expect(await s.linkDump('dumps/0100000000ABC000')).toBe(true);
    expect(s.dumpLink?.state).toBe('linked');
    expect(s.initDumpDir).toBe('dumps/0100000000ABC000');
    expect(s.verifyDump).toBe('dumps/0100000000ABC000');
    await s.unlinkDump();
    expect(s.dumpLink?.state).toBe('unlinked');
  });

  it('keeps live smoke runs as history and loads their screenshots', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    s.labSelectedTargetId = 'android-adb:T1:dev.nxnative.android.test.peanuts';
    s.labTitleId = '0100000000ABC000';
    s.rehearseMode = false;
    await s.runLabSmoke(null);
    await s.runLabSmoke(null);
    const live = s.labRuns.length;
    s.rehearseMode = true;
    await s.runLabSmoke(null);
    expect(s.labRuns.length).toBe(live);
    expect(s.labRunIndex).toBe(live - 1);
  });

  it('sliders write the planner insets text', () => {
    const s = new StudioStore(makeBackend());
    s.setInsets({ left: 0.035, top: 0, right: 0, bottom: 0 });
    expect(s.insetsText).toBe('0.035,0,0,0');
    s.setInsets({ left: 0, top: 0, right: 0, bottom: 0 });
    expect(s.insetsText).toBe('');
  });

  it('loads runtime profile and patch checks on project open, saves edits, and opens verify view', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    await s.openProject('proj');
    await Promise.resolve();
    expect(api.runtimeLoad).toHaveBeenCalledWith('proj');
    expect(api.patchesCheck).toHaveBeenCalled();
    expect(s.runtimeDoc?.engineBaseline).toBe(14);
    expect(s.patchesReport?.valid).toBe(true);

    const saved = await s.saveRuntime();
    expect(saved?.manifestUpdated).toBe(true);
    expect(api.runtimeSave).toHaveBeenCalledTimes(1);

    await s.linkDump('dumps/0100000000ABC000');
    const checked = await s.savePatches('format = "patch-ops/1"\n');
    expect(checked?.dumpChecked).toBe(true);
    expect(api.patchesSave).toHaveBeenCalledWith('proj', 'format = "patch-ops/1"\n', 'dumps/0100000000ABC000');

    s.sendArtifactToVerify('dist/game.pnk');
    expect(s.subView).toBe('verify');
    expect(s.verifyPath).toBe('dist/game.pnk');
    await Promise.resolve();
    expect(api.verify).toHaveBeenCalled();
  });

  it('loads local recomp toolchain, probes Switch inputs, runs ingest, and refreshes guide', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);
    await s.loadRecompEnv();
    expect(s.recompDoctorReport?.readyForIngest).toBe(true);
    expect(s.recompEngines).toHaveLength(2);
    expect(s.effectiveWorkDir).toBe('work/demo/workspace');

    s.addRecompInputs(['games/Base.nsp', 'games/Update_v1.0.4.nsp']);
    const probed = await s.probeSwitchFiles();
    expect(probed?.groups[0].latestUpdateVersion).toBe(262144);
    expect(s.recompBaseTitleId).toBe('0100000000ABC000');
    expect(s.effectiveWorkDir).toBe('work/demo/0100000000ABC000');

    const ing = await s.runRecompIngest(false);
    expect(ing?.extractedModules).toEqual(['main']);
    expect(s.initDumpDir).toBe('work/demo/0100000000ABC000');
    expect(api.recompNext).toHaveBeenCalled();

    const conn = await s.connectEngine({ engineId: 'peanuts', setActive: true, dryRun: false });
    expect(conn?.action).toBe('cloned_repo');
    expect(api.recompConnectEngine).toHaveBeenCalled();

    await s.installToolchain('peanuts');
    expect(s.setupComplete).toBe(true);
    expect(api.toolchainInstall).toHaveBeenCalledWith('peanuts');

    await s.pickAndSaveProdKeys('keys/prod.keys');
    expect(s.recompEnv.prodKeys).toBe('keys/prod.keys');
  });

  it('builds nximport_cli and ports patches across ExeFS updates', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);

    const imp = await s.buildRecompImporter(false);
    expect(imp?.ok).toBe(true);
    expect(imp?.binaryPath).toContain('nximport_cli');
    expect(api.recompDoctor).toHaveBeenCalled();

    // Missing paths / project show validation error cleanly.
    expect(await s.runRecompPortUpdate(false)).toBeNull();
    expect(s.recompError).toContain('old ExeFS');

    s.recompOldExefsDir = 'dumps/v1/exefs';
    s.recompNewExefsDir = 'dumps/v2/exefs';
    expect(await s.runRecompPortUpdate(false)).toBeNull();
    expect(s.recompError).toContain('kit project');

    s.projectDir = 'projects/demo';
    s.recompPortVersion = '1.0.4';
    const port = await s.runRecompPortUpdate(false);
    expect(port?.ok).toBe(true);
    expect(port?.portedItems[0].newOffset).toBe(0x1080);
    expect(port?.buildTomlSnippet).toContain('[builds."1.0.4"]');
    expect(api.recompPortUpdate).toHaveBeenCalledWith({
      oldExefsDir: 'dumps/v1/exefs',
      newExefsDir: 'dumps/v2/exefs',
      projectDir: 'projects/demo',
      versionLabel: '1.0.4',
      dryRun: false,
    });
  });

  it('inspects export certificates, passes certPath to signed export, compiles profile.bin preview, and clears stale state on project switch', async () => {
    const api = makeBackend();
    const s = new StudioStore(api);

    // Requires project for compileProfilePreview
    expect(await s.compileProfilePreview()).toBeNull();
    expect(s.profileCompileError).toContain('kit project');

    await s.openProject('proj-a');
    const compiled = await s.compileProfilePreview();
    expect(compiled?.ok).toBe(true);
    expect(compiled?.byteLen).toBe(128);
    expect(api.compileProfile).toHaveBeenCalledWith('proj-a', null);

    // Empty cert path yields validation error
    expect(await s.inspectExportCert()).toBeNull();
    expect(s.exportCertError).toContain('kit.cert');

    s.exportCertPath = 'certs/kit.cert';
    const cert = await s.inspectExportCert();
    expect(cert?.role).toBe('official_catalog');
    expect(api.inspectCert).toHaveBeenCalledWith('certs/kit.cert', null, null, null);

    s.exportTarget = 'peanuts';
    s.exportKeyId = 'key-1';
    s.exportOutput = 'dist/official.pnk';
    const signed = await s.exportSignedProject(true);
    expect(signed?.verifyReport.trustTier).toBe('official');
    expect(api.exportSignedProject).toHaveBeenLastCalledWith(
      'peanuts',
      'proj-a',
      'dist/official.pnk',
      'key-1',
      true,
      'certs/kit.cert',
    );

    // Switching projects clears stale compile preview and cert state
    await s.openProject('proj-b');
    expect(s.profileCompileReport).toBeNull();
    expect(s.exportCertInfo).toBeNull();
    expect(s.exportCertPath).toBe('');

    s.exportCertPath = 'certs/other.cert';
    await s.inspectExportCert();
    s.clearExportCert();
    expect(s.exportCertPath).toBe('');
    expect(s.exportCertInfo).toBeNull();
    expect(s.exportCertError).toBeNull();
  });
});
