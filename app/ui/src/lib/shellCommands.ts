import { commands, palette } from './commands.svelte';
import { toasts } from './toasts.svelte';
import { workspace } from './workspace.svelte';

/** The commands of the shell itself: the palette and the tabs. */
export function registerShellCommands(): void {
  commands.add(
    { id: 'palette', label: 'Command palette', keys: 'Ctrl K', run: () => (palette.open = !palette.open) },
    {
      id: 'tab.close', label: 'Close tab', keys: 'Ctrl W', when: () => !!workspace.active,
      run: () => { if (workspace.active) workspace.close(workspace.active); },
    },
    {
      id: 'tab.reopen', label: 'Reopen closed tab', keys: 'Ctrl Shift T', when: () => workspace.canReopen,
      run: () => workspace.reopen(),
    },
    { id: 'tab.next', label: 'Next tab', keys: 'Ctrl Tab', when: () => workspace.tabs.length > 0, run: () => workspace.cycle(1) },
    { id: 'tab.prev', label: 'Previous tab', keys: 'Ctrl Shift Tab', when: () => workspace.tabs.length > 0, run: () => workspace.cycle(-1) },
  );

  if (import.meta.env.DEV) {
    // Made-up files, to try the tabs before the library can open real ones.
    commands.add({
      id: 'dev.samples', label: 'Open sample tabs', run: () => {
        workspace.open('mncf', 'games/lumen-drift.mncf', 'lumen-drift.mncf', { path: 'games/lumen-drift.mncf' });
        workspace.open('pack', 'packs/favourites.mncp', 'favourites.mncp', { path: 'packs/favourites.mncp' });
        workspace.open('port', 'lumen-drift.mncf to 1.1.0', 'Port to 1.1.0', { file: 'lumen-drift.mncf', to: '1.1.0' });
        toasts.show('Opened three sample tabs', 'ok');
      },
    });
  }
}
