/** What the Import screen gets from the Rust side (app/src-tauri/src/convert.rs), and the calls that get it. */

export type Kind = 'atmosphere' | 'ips' | 'ips32' | 'pchtxt' | 'mncf';

/** One file with cheats: on its own, in a folder, in a ZIP, or in a pack. */
export interface SourceFile {
  /** The file on disk; for an entry, the ZIP or pack it is in. */
  path: string;
  entry: string | null;
  /** Where it is, from the dropped thing's name down. */
  name: string;
  kind: Kind;
  buildId: string | null;
  gameId: string | null;
  gameName: string | null;
  version: string | null;
  /** Cheats with code, or patches. */
  count: number;
  /** EdiZon section markers. */
  sections: number;
}

export interface Skipped {
  name: string;
  why: string;
}

/** What one dropped or picked path holds. */
export interface Found {
  path: string;
  name: string;
  container: 'file' | 'folder' | 'zip' | 'pack';
  sources: SourceFile[];
  skipped: Skipped[];
  others: number;
  error: string | null;
}

export interface ModuleInfo {
  name: string;
  buildId: string;
}

export interface DumpInfo {
  path: string;
  gameId: string | null;
  modules: ModuleInfo[];
  /** A main.changed.tsv lists the places an emulator rewrote. */
  changed: boolean;
}

/** One source of a job, resolved: its build, version and the dump it is checked against. */
export interface JobSource {
  file: SourceFile;
  buildId: string | null;
  version: string | null;
  dump: string | null;
  module: string | null;
}

export interface Job {
  id: number;
  sources: JobSource[];
  gameId: string;
  name: string | null;
  origin: string | null;
  author: string | null;
  values: boolean;
  asm: boolean;
  exclude: boolean;
}

export interface BuildRow {
  key: string;
  buildId: string | null;
  version: string;
  checked: string | null;
  excluded: number;
  sources: number[];
}

export type Outcome = 'pattern' | 'build' | 'raw' | 'restore' | 'unreadable';

export interface CheatRow {
  id: string;
  name: string;
  /** Empty where the row is about every build. */
  build: string;
  outcome: Outcome;
  why: string;
  notes: string[];
}

export interface JobResult {
  text: string;
  name: string;
  gameId: string;
  gameName: string | null;
  builds: BuildRow[];
  cheats: CheatRow[];
  authors: string[];
  warnings: string[];
  notes: string[];
}

export interface Failure {
  code: string;
  message: string;
}

export interface Saved {
  path: string;
  written: boolean;
}

export interface SaveRequest {
  text: string;
  beside: string | null;
  folder: string | null;
  name: string;
}

export interface BackRequest {
  text: string;
  folder: string;
  dumps: [string, string][];
  sources: JobSource[];
  replace: boolean;
}

export interface BackRow {
  build: string;
  name: string | null;
  path: string | null;
  written: number;
  skipped: [string, string][];
  reason: string | null;
  same: number | null;
  differ: string[];
  missing: string[];
  /** What went wrong for this build alone: its source did not read, or its file could not be written. */
  error: string | null;
}

export interface Back {
  rows: BackRow[];
  conflicts: string[];
}

export interface Progress {
  job: number;
  done: number;
  total: number;
}

/** The calls the Import screen makes. Tests give their own. */
export interface Backend {
  inspect(paths: string[]): Promise<Found[]>;
  dumps(folders: string[], fresh: boolean): Promise<DumpInfo[]>;
  run(job: Job): Promise<JobResult>;
  stop(): Promise<boolean>;
  save(request: SaveRequest): Promise<Saved>;
  back(request: BackRequest): Promise<Back>;
  /** Hears the progress of the job that runs; returns a function that stops listening. */
  progress(on: (p: Progress) => void): Promise<() => void>;
}

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export const tauriBackend: Backend = {
  inspect: (paths) => call('convert_inspect', { paths }),
  dumps: (folders, fresh) => call('convert_dumps', { folders, fresh }),
  run: (job) => call('convert_run', { job }),
  stop: () => call('convert_stop', {}),
  save: (request) => call('convert_save', { request }),
  back: (request) => call('convert_back', { request }),
  progress: async (on) => {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<Progress>('convert-progress', (e) => on(e.payload));
  },
};

/** A failure from the Rust side, or any other error, as words. */
export function failureText(e: unknown): string {
  if (e && typeof e === 'object' && 'message' in e) return String((e as Failure).message);
  return String(e);
}

export function failureCode(e: unknown): string {
  return e && typeof e === 'object' && 'code' in e ? String((e as Failure).code) : 'error';
}
