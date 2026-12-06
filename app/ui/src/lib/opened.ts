import { openPaths } from '../editor/tab';
import { workspace } from './workspace.svelte';

const name = (p: string) => p.split(/[\\/]/).pop() || p;

/** Opens what the system handed to Mistel: cheat files in the editor, packs in their own tab. */
export function openHanded(paths: string[]): void {
  openPaths(paths.filter((p) => /\.mncf$/i.test(p)));
  for (const p of paths.filter((p) => /\.mncp$/i.test(p))) workspace.open('pack', p, name(p), { path: p });
}

/**
 * Opens the files this start was given (a double click on a file, "Open with"), and later those of
 * every further start, which hands its files to this window instead of opening a second one.
 */
export async function openHandedFiles(): Promise<void> {
  const { invoke } = await import('@tauri-apps/api/core');
  const { listen } = await import('@tauri-apps/api/event');
  const take = () => invoke<string[]>('opened_files').then(openHanded);
  await listen('files-opened', () => void take());
  await take();
}
