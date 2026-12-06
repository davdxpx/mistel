/**
 * The player's folders the app reads: dump folders (the code of each game version, from their own console).
 * Settings will own them; until then the editor adds a dump folder where its check needs one.
 */
const KEY = 'mistel.folders';

function load(): { dumps: string[] } {
  try {
    const raw = JSON.parse(globalThis.localStorage?.getItem(KEY) ?? 'null');
    if (raw && Array.isArray(raw.dumps)) return { dumps: raw.dumps.filter((d: unknown) => typeof d === 'string') };
  } catch {
    // a broken entry is the same as none
  }
  return { dumps: [] };
}

export const folders = $state(load());

export function addDumpFolder(path: string): void {
  if (folders.dumps.includes(path)) return;
  folders.dumps.push(path);
  try {
    globalThis.localStorage?.setItem(KEY, JSON.stringify($state.snapshot(folders)));
  } catch {
    // a full store keeps the folder for this session only
  }
}
