import { library } from './library/store.svelte';

/**
 * The player's dump folders (the code of each game version, from their own console). They are the library's
 * dump folders, so the Library, the editor's check and later Settings share one list.
 */
export async function dumpFolders(): Promise<string[]> {
  await library.loadConfig();
  return $state.snapshot(library.config.dumpFolders);
}

export async function addDumpFolder(path: string): Promise<void> {
  await library.loadConfig();
  const c = $state.snapshot(library.config);
  if (!c.dumpFolders.includes(path)) await library.setConfig({ ...c, dumpFolders: [...c.dumpFolders, path] });
}
