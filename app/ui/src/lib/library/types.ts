/** The serde types of `mistel-core`'s library index and of the app's library commands, as the window gets them. */

export interface CoreError {
  kind: string;
  code: string | null;
  message: string;
}

export type FitState = 'fits' | 'needs-port' | 'stays-off' | 'not-there';

export interface Fit {
  cheat: string;
  state: FitState;
  reason: string;
}

export interface VersionFit {
  build_id: string;
  checked: boolean;
  cheats: Fit[];
}

export interface CheatInfo {
  id: string;
  name: string | null;
  group: string | null;
}

export interface BuildInfo {
  key: string;
  version: string;
  main: string | null;
}

export interface FileEntry {
  path: string;
  in_pack: string | null;
  modified: number;
  size: number;
  error: CoreError | null;
  name: string;
  game_id: string;
  game_name: string | null;
  file_version: string | null;
  id: string | null;
  authors: string[];
  signature: string;
  key_ids: string[];
  cheats: CheatInfo[];
  builds: BuildInfo[];
  warnings: string[];
  fits: VersionFit[];
}

export interface PackEntry {
  path: string;
  modified: number;
  size: number;
  error: CoreError | null;
  name: string;
  id: string | null;
  file_version: string | null;
  signature: string;
  key_ids: string[];
  files: [string, string][];
}

export interface Dump {
  path: string;
  game_id: string | null;
  build_id: string;
  modules: string[];
}

export interface GameVersion {
  build_id: string;
  versions: string[];
  dump: string | null;
}

export interface Game {
  game_id: string;
  name: string | null;
  versions: GameVersion[];
  files: number[];
}

export interface Index {
  games: Game[];
  files: FileEntry[];
  packs: PackEntry[];
  dumps: Dump[];
  problems: [string, string][];
}

export interface KeyInfo {
  name: string;
  key_id: string;
  public: string;
  created: string;
  state: string;
  next: string | null;
}

export interface Target {
  name: string;
  path: string;
}

export interface Config {
  folders: string[];
  dumpFolders: string[];
  targets: Target[];
}

export interface PackFileInfo {
  path: string;
  sha256: string;
  status: string;
  size: number;
  gameId: string | null;
  gameName: string | null;
  fileVersion: string | null;
  signature: string | null;
  keyIds: string[];
  authors: string[];
}

export interface PackDetails {
  path: string;
  size: number;
  name: string;
  about: string | null;
  authors: string[];
  id: string | null;
  fileVersion: string | null;
  signature: string;
  signers: string[];
  keyIds: string[];
  updateUrl: string | null;
  changes: { version: string; date: string | null; text: string | null }[];
  files: PackFileInfo[];
  warnings: string[];
}

export interface CopyItem {
  from: string;
  inPack?: string | null;
  to: string;
  asFile?: boolean;
  /** Leave another file of the same name where it lands as it is. */
  keepOther?: boolean;
}

/** What a copy finds where it would land. */
export type CopyState = 'same' | 'newer' | 'differs' | 'missing';

export interface Copied {
  written: number;
  /** Places that hold a newer version of the same file, left as they were. */
  kept: string[];
  /** Places with another file of the same name, left as they were because the item asked to keep it. */
  others: string[];
  /** Stopped before the last item; what is above was done. */
  stopped: boolean;
}
