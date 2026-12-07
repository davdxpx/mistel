/** The serde types of the Release commands (app/src-tauri/src/release.rs) and the calls the window makes. */

/** Where the bytes of a cheat file are: a file, or one file in a pack. */
export interface Source {
  path: string;
  inPack?: string | null;
}

export interface Item {
  id: string;
  name: string;
}

export interface PackFileInfo {
  path: string;
  source: Source;
  name: string;
  id: string | null;
  version: string | null;
  gameId: string | null;
  /** ok, or why it is not usable: hash, missing, or the file's error. */
  status: string;
}

export interface Candidate {
  source: Source;
  version: string | null;
  date: string | null;
  keyIds: string[];
}

export interface Opened {
  pack: boolean;
  path: string;
  fileName: string;
  name: string;
  version: string | null;
  id: string | null;
  url: string | null;
  signature: string;
  keyIds: string[];
  signers: string[];
  gameId: string | null;
  gameName: string | null;
  authors: string[];
  about: string | null;
  cheats: Item[];
  files: PackFileInfo[];
  history: Candidate[];
  /** Not changed since it was signed: it can stand for the version players have. */
  unchanged: boolean;
}

export interface PackItem {
  path: string;
  from: Source;
}

export interface Draft {
  path: string | null;
  pack: boolean;
  previous: Source | null;
  text: string;
  renamed: [string, string][];
  fixed: string[];
  id: string | null;
  url: string | null;
  keys: string[];
  name: string;
  authors: string[];
  about: string;
  files: PackItem[];
  packs: string[];
}

export type ChangeKind = 'added' | 'fixed' | 'renamed' | 'removed' | 'changed';

export interface Change {
  kind: ChangeKind;
  id: string;
  name: string;
  was: string | null;
}

export interface Hint {
  removed: string;
  added: string;
  name: string;
}

export interface CheckRow {
  label: string;
  state: 'ok' | 'warn' | 'bad';
  detail: string[];
}

export interface Preview {
  version: string;
  previousVersion: string | null;
  previousKeyIds: string[];
  previousSignature: string | null;
  changes: Change[];
  hints: Hint[];
  kept: Item[];
  checks: CheckRow[];
  problems: number;
  notes: string[];
  keyNote: { text: string; state: 'ok' | 'warn' | 'bad' };
  id: string | null;
  url: string | null;
  fileName: string;
}

export interface Written {
  path: string;
  copy: string | null;
  version: string;
  signedBy: string[];
  lines: string[];
  packs: [string, string][];
  packErrors: string[];
  /** Why the copy into the folder was not written; the release over the file stands. */
  copyError: string | null;
}

export type Outcome = ({ outcome: 'written' } & Written) | { outcome: 'exists'; path: string; version: string | null };

/** Whether a pack can take the new version of a file: why not, or null. */
export interface PackUse {
  path: string;
  why: string | null;
}

export interface ReleaseBackend {
  open(path: string): Promise<Opened>;
  packs(paths: string[]): Promise<PackUse[]>;
  preview(draft: Draft): Promise<Preview>;
  write(draft: Draft, folder: string | null, replace: boolean): Promise<Outcome>;
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export const tauriRelease: ReleaseBackend = {
  open: (path) => invoke('release_open', { path }),
  packs: (paths) => invoke('release_packs', { paths }),
  preview: (draft) => invoke('release_preview', { draft }),
  write: (draft, folder, replace) => invoke('release_write', { draft, folder, replace }),
};
