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
    await tauriStudio.exportProject('mnmf', 'proj', 'out.mnmf', true);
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

    expect(invoked).toEqual([
      { cmd: 'studio_targets', args: {} },
      { cmd: 'studio_verify', args: { path: 'a.mnmf', dump: 'dump', trust: 'trusted.toml' } },
      {
        cmd: 'studio_export',
        args: { target: 'mnmf', projectDir: 'proj', outputPath: 'out.mnmf', dryRun: true },
      },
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
    ]);
  });
});
