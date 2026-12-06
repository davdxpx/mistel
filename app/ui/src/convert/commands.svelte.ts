import { commands } from '$lib/commands.svelte';
import { addDumpFolder, folders } from '$lib/folders.svelte';
import { inTauri } from '$lib/status.svelte';
import { toasts } from '$lib/toasts.svelte';
import { workspace } from '$lib/workspace.svelte';
import { tauriBackend } from './api';
import { Queue } from './queue.svelte';

/** The one import queue of the window. */
export const queue = new Queue(tauriBackend, typeof localStorage === 'undefined' ? null : localStorage, () =>
  $state.snapshot(folders.dumps),
);

/** The file kinds the pickers offer: what the converter reads. */
export const EXTENSIONS = ['txt', 'zip', 'ips', 'ips32', 'pchtxt', 'mncf', 'mncp'];

async function dialog() {
  if (!inTauri) {
    toasts.show('Picking files needs the Mistel window', 'warn');
    return null;
  }
  return import('@tauri-apps/plugin-dialog');
}

/** Asks for cheat files, ZIPs and packs, and puts them in the queue. */
export async function pickFiles(): Promise<void> {
  const d = await dialog();
  const picked = await d?.open({
    multiple: true,
    title: 'Import cheat files',
    filters: [{ name: 'Cheat files, ZIPs and packs', extensions: EXTENSIONS }],
  });
  if (picked) await queue.add(Array.isArray(picked) ? picked : [picked]);
}

/** Asks for folders with cheat files, such as an atmosphere folder, and puts them in the queue. */
export async function pickFolders(): Promise<void> {
  const d = await dialog();
  const picked = await d?.open({ directory: true, multiple: true, title: 'Import cheat folders' });
  if (picked) await queue.add(Array.isArray(picked) ? picked : [picked]);
}

/** Asks for a folder; null when the player cancels. */
export async function pickFolder(title: string): Promise<string | null> {
  const d = await dialog();
  const picked = await d?.open({ directory: true, title });
  return typeof picked === 'string' ? picked : null;
}

/** Adds a dump folder for the game code, then looks into the dumps again. */
export async function addDumps(): Promise<void> {
  const dir = await pickFolder('Pick a dump folder');
  if (!dir) return;
  addDumpFolder(dir);
  await queue.refreshDumps(true);
}

const onImport = () => workspace.screen === 'convert' && !workspace.activeTab;

/** Import, convert and stop, from the keys and the command palette. */
export function registerConvertCommands(): void {
  commands.add(
    {
      id: 'convert.files', label: 'Import cheat files',
      run: () => {
        workspace.go('convert');
        void pickFiles();
      },
    },
    {
      id: 'convert.folders', label: 'Import cheat folders',
      run: () => {
        workspace.go('convert');
        void pickFolders();
      },
    },
    {
      id: 'convert.run', label: 'Convert the waiting files', keys: 'Ctrl Enter',
      when: () => onImport() && !queue.running && queue.ready.length > 0,
      run: () => void queue.run(),
    },
    { id: 'convert.stop', label: 'Stop converting', keys: 'Escape', when: () => onImport() && queue.running, run: () => queue.stop() },
  );
}
