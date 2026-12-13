import { beforeEach, describe, expect, it, vi } from 'vitest';

const invoked: { cmd: string; args: Record<string, unknown> }[] = [];

vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
    invoked.push({ cmd, args });
    return {};
  },
}));

const { tauriStudio } = await import('./api');

beforeEach(() => {
  invoked.length = 0;
});

describe('tauriStudio IPC bindings', () => {
  it('invokes all studio backend commands with camelCase keys', async () => {
    await tauriStudio.targets();
    await tauriStudio.verify('a.mnmf', 'dump', 'trusted.toml');
    await tauriStudio.verify('a.pnk', null, null, 'root.pub', 'revoked.toml', '2026-12-13');
    await tauriStudio.exportProject('mnmf', 'proj', 'out.mnmf', true);
    await tauriStudio.exportSignedProject('peanuts', 'proj', 'out.pnk', 'key123', true);
    await tauriStudio.exportSignedProject('peanuts', 'proj', 'out.pnk', 'key123', false, 'kit.cert');
    await tauriStudio.inspectCert('kit.cert', 'root.pub', 'revoked.toml', '2026-12-13');
    await tauriStudio.compileProfile('proj', 'out/profile.bin');
    await tauriStudio.compileProfile('proj');
    await tauriStudio.openProject('proj');
    await tauriStudio.diff('old.pnk', 'new.pnk');
    await tauriStudio.contentList('Common.szs', 'Common.msbt');
    await tauriStudio.contentPreview('Common.szs', ['r1.toml'], ['peanuts_online'], 'en');
    await tauriStudio.contentApply('Common.szs', 'out.szs', ['r1.toml'], [], null);
    await tauriStudio.contentSaveRecipe(
      'recipes/online.toml',
      {
        id: 'online-labels',
        layer: 'kit_content',
        when: 'feature:peanuts_online',
        kind: 'msbt',
        target: 'Common.szs!Common.msbt',
        expectSha256: null,
        expectFormat: 'msbt',
        locale: 'en',
        entries: { '1042': 'Peanuts Online' },
      },
      'Common.szs',
    );
    await tauriStudio.displayPlan('screen.toml', '20:9', 'docked', '0.02,0,0.02,0', 'panes.json', 'Hud.bflyt');
    await tauriStudio.dumpInspect('dump/0100000000ABC000');
    await tauriStudio.initProject('dump/0100000000ABC000', 'proj', 'Demo Game', ['peanuts'], '1.0.2', true);
    await tauriStudio.adbStatus('/managed/adb');
    await tauriStudio.labDiscover('/managed/adb');
    await tauriStudio.labValidateTarget('/managed/adb', 'android-adb:SER1:dev.nxnative.android.test.peanuts');
    await tauriStudio.labPush('/managed/adb', 'android-adb:SER1:dev.nxnative.android.test.peanuts', 'demo.pnk', true);
    await tauriStudio.labPullSeeds('/managed/adb', 'android-adb:SER1:dev.nxnative.android.test.peanuts', '0100000000ABC000', 'proj/seeds', true);
    await tauriStudio.labSmoke('/managed/adb', 'android-adb:SER1:dev.nxnative.android.test.peanuts', '0100000000ABC000', ['16:9', '20:9'], 20, 'smoke-out', true);

    expect(invoked).toEqual([
      { cmd: 'studio_targets', args: {} },
      {
        cmd: 'studio_verify',
        args: { path: 'a.mnmf', dump: 'dump', trust: 'trusted.toml', rootKey: null, revoked: null, atDate: null },
      },
      {
        cmd: 'studio_verify',
        args: {
          path: 'a.pnk',
          dump: null,
          trust: null,
          rootKey: 'root.pub',
          revoked: 'revoked.toml',
          atDate: '2026-12-13',
        },
      },
      {
        cmd: 'studio_export',
        args: { target: 'mnmf', projectDir: 'proj', outputPath: 'out.mnmf', dryRun: true },
      },
      {
        cmd: 'studio_export_signed',
        args: {
          target: 'peanuts',
          projectDir: 'proj',
          outputPath: 'out.pnk',
          keyId: 'key123',
          certPath: null,
          dryRun: true,
        },
      },
      {
        cmd: 'studio_export_signed',
        args: {
          target: 'peanuts',
          projectDir: 'proj',
          outputPath: 'out.pnk',
          keyId: 'key123',
          certPath: 'kit.cert',
          dryRun: false,
        },
      },
      {
        cmd: 'studio_inspect_cert',
        args: {
          certPath: 'kit.cert',
          rootKey: 'root.pub',
          revoked: 'revoked.toml',
          atDate: '2026-12-13',
        },
      },
      {
        cmd: 'studio_compile_profile',
        args: { projectDir: 'proj', outputPath: 'out/profile.bin' },
      },
      {
        cmd: 'studio_compile_profile',
        args: { projectDir: 'proj', outputPath: null },
      },
      { cmd: 'studio_project_open', args: { projectDir: 'proj' } },
      { cmd: 'studio_diff', args: { oldPath: 'old.pnk', newPath: 'new.pnk' } },
      { cmd: 'studio_content_list', args: { path: 'Common.szs', inner: 'Common.msbt' } },
      {
        cmd: 'studio_content_preview',
        args: { target: 'Common.szs', recipes: ['r1.toml'], features: ['peanuts_online'], locale: 'en' },
      },
      {
        cmd: 'studio_content_apply',
        args: { input: 'Common.szs', output: 'out.szs', recipes: ['r1.toml'], features: [], locale: null },
      },
      {
        cmd: 'studio_content_save_recipe',
        args: {
          outputPath: 'recipes/online.toml',
          draft: {
            id: 'online-labels',
            layer: 'kit_content',
            when: 'feature:peanuts_online',
            kind: 'msbt',
            target: 'Common.szs!Common.msbt',
            expectSha256: null,
            expectFormat: 'msbt',
            locale: 'en',
            entries: { '1042': 'Peanuts Online' },
          },
          sourceFile: 'Common.szs',
        },
      },
      {
        cmd: 'studio_display_plan',
        args: {
          screenTomlPath: 'screen.toml',
          aspect: '20:9',
          mode: 'docked',
          insets: '0.02,0,0.02,0',
          panesJsonPath: 'panes.json',
          blytPath: 'Hud.bflyt',
        },
      },
      { cmd: 'studio_dump_inspect', args: { dumpDir: 'dump/0100000000ABC000' } },
      {
        cmd: 'studio_init_project',
        args: {
          dumpDir: 'dump/0100000000ABC000',
          projectDir: 'proj',
          name: 'Demo Game',
          targets: ['peanuts'],
          version: '1.0.2',
          force: true,
        },
      },
      { cmd: 'studio_adb_status', args: { adb: '/managed/adb' } },
      { cmd: 'studio_lab_discover', args: { adb: '/managed/adb' } },
      {
        cmd: 'studio_lab_validate_target',
        args: { adb: '/managed/adb', targetId: 'android-adb:SER1:dev.nxnative.android.test.peanuts' },
      },
      {
        cmd: 'studio_lab_push',
        args: {
          adb: '/managed/adb',
          targetId: 'android-adb:SER1:dev.nxnative.android.test.peanuts',
          artifactPath: 'demo.pnk',
          dryRun: true,
        },
      },
      {
        cmd: 'studio_lab_pull_seeds',
        args: {
          adb: '/managed/adb',
          targetId: 'android-adb:SER1:dev.nxnative.android.test.peanuts',
          titleId: '0100000000ABC000',
          outDir: 'proj/seeds',
          dryRun: true,
        },
      },
      {
        cmd: 'studio_lab_smoke',
        args: {
          adb: '/managed/adb',
          targetId: 'android-adb:SER1:dev.nxnative.android.test.peanuts',
          titleId: '0100000000ABC000',
          aspects: ['16:9', '20:9'],
          seconds: 20,
          outDir: 'smoke-out',
          dryRun: true,
        },
      },
    ]);
  });
});
