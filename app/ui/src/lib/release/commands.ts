import { commands } from '../commands.svelte';
import { handoff } from '../handoff.svelte';
import { openSettings } from '../settings/store.svelte';
import { inTauri } from '../status.svelte';
import { toasts } from '../toasts.svelte';
import { workspace } from '../workspace.svelte';

/** Hands a file or pack to the Release screen and goes there; an empty path starts a new pack. */
export function releaseIt(path: string): void {
  handoff.release = { path };
  workspace.go('release');
}

async function pick(pack: boolean): Promise<void> {
  if (!inTauri) return void toasts.show('Picking files needs the Mistel window', 'warn');
  const { open } = await import('@tauri-apps/plugin-dialog');
  const picked = await open({
    multiple: false,
    title: pack ? 'Release a new version of a pack' : 'Release a cheat file',
    filters: [pack ? { name: 'Packs', extensions: ['mncp'] } : { name: 'Cheat files', extensions: ['mncf'] }],
  });
  if (typeof picked === 'string') releaseIt(picked);
}

/** The palette's commands for releases and for the settings they need. */
export function registerReleaseCommands(): void {
  commands.add(
    { id: 'release.file', label: 'Release a cheat file', run: () => void pick(false) },
    { id: 'release.pack', label: 'Release a new version of a pack', run: () => void pick(true) },
    { id: 'release.new', label: 'New pack', run: () => releaseIt('') },
    { id: 'settings.keys', label: 'Signing keys', run: () => openSettings('keys') },
    { id: 'settings.trust', label: 'Authors you trust', run: () => openSettings('keys') },
    { id: 'settings.folders', label: 'Folders: cheat files, dumps, releases', run: () => openSettings('folders') },
    { id: 'settings.look', label: 'Look: theme, density, motion, text size', run: () => openSettings('look') },
  );
}
