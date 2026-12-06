/** What the editor gets from the Rust side (app/src-tauri/src/editor.rs), and the calls that get it. */

export interface Named {
  value: string;
  name: string;
}

export interface ValueView {
  id: string;
  typ: string;
  /** Numbers are text as the file writes them. */
  default: string;
  min: string | null;
  max: string | null;
  step: string | null;
  unit: string | null;
  choices: Named[] | null;
  flags: Named[] | null;
  /** What writes the value, in words: "fmov", "u32 write". */
  written: string[];
  /** The instruction of an `encode` that writes it. */
  encode: string | null;
  /** For fmov: the values next to the default that fmov can hold. */
  steps: string[];
}

export interface CheatView {
  index: number;
  id: string;
  name: string;
  about: string | null;
  group: string | null;
  tags: string[];
  master: boolean;
  run: string;
  duration: string | null;
  hold: string | null;
  toggle: string | null;
  press: string | null;
  requires: string[];
  excludes: string[];
  radio: string | null;
  /** Why the cheat is refused whatever the runtime, as a reason code. */
  problem: string | null;
  values: ValueView[];
}

export interface BuildView {
  key: string;
  version: string;
  main: string | null;
}

export interface Model {
  name: string;
  gameId: string;
  gameName: string | null;
  builds: BuildView[];
  cheats: CheatView[];
  presets: Named[];
}

export interface FileError {
  code: string;
  message: string;
}

export interface Parsed {
  model: Model | null;
  error: FileError | null;
}

export type Val =
  | { t: 'str'; v: string }
  | { t: 'num'; v: string }
  | { t: 'bool'; v: boolean }
  | { t: 'strs'; v: string[] };

export type Edit =
  | { op: 'set'; cheat: number; key: string[]; value: Val | null }
  | { op: 'addCheat'; group: string | null };

export interface Edited {
  text: string;
  parsed: Parsed;
  cheat: number;
  /** The text was not in the library's layout before, so more than the one key changed. */
  reformatted: boolean;
}

export interface Problem {
  cheat: number | null;
  name: string;
  severity: 'error' | 'warning';
  reason: string;
  builds: string[];
  fits: string[];
  port: boolean;
  text: string | null;
}

export interface PlaceRow {
  build: string;
  op: number;
  kind: string;
  at: string;
  expect: string;
  writes: string;
  ok: boolean;
}

export interface AsmLine {
  addr: string;
  text: string;
  mark: 'game' | 'cheat' | null;
}

export interface OpDetail {
  op: number;
  kind: string;
  pattern: string | null;
  patternOk: boolean;
  place: string | null;
  expect: string | null;
  expectOk: boolean;
  listing: AsmLine[];
  note: string | null;
}

export interface BuildState {
  key: string;
  version: string;
  dump: boolean;
}

export interface Check {
  errors: number;
  warnings: number;
  problems: Problem[];
  builds: BuildState[];
  checked: string | null;
  places: PlaceRow[];
  detail: OpDetail[];
  note: string | null;
}

export interface CheckRequest {
  text: string;
  cheat: number | null;
  build: string | null;
  dumps: string[];
}

export interface FileText {
  text: string;
  /** When the file was last changed, in ms since 1970, where the system says. */
  modified: number | null;
}

/** The calls the editor makes. Tests give their own. */
export interface Backend {
  read(path: string): Promise<FileText>;
  parse(text: string): Promise<Parsed>;
  edit(text: string, edit: Edit): Promise<Edited>;
  check(request: CheckRequest): Promise<Check>;
  save(path: string, text: string): Promise<void>;
}

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export const tauriBackend: Backend = {
  read: (path) => call('mncf_read', { path }),
  parse: (text) => call('mncf_parse', { text }),
  edit: (text, edit) => call('mncf_edit', { text, edit }),
  check: (request) => call('mncf_check', { request }),
  save: (path, text) => call('mncf_save', { path, text }),
};
