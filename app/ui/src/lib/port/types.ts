/** What the Port screen gets from the Rust side (app/src-tauri/src/port.rs). */

export interface Source {
  path: string;
  inPack: string | null;
}

export interface BuildFacts {
  key: string;
  version: string;
  /** The main module's build ID, upper case. */
  main: string | null;
}

export interface FileFacts {
  file: string;
  name: string;
  gameId: string;
  gameName: string | null;
  builds: BuildFacts[];
  cheats: number;
  signature: string;
}

export interface MainFacts {
  /** The main module itself, also where a dump folder was picked. */
  path: string;
  buildId: string | null;
  size: number;
}

export interface RunRequest {
  run: string;
  source: Source;
  old: string;
  new: string;
  from: string | null;
  version: string | null;
  /** The window's count of runs of this name; each progress event carries it back. */
  attempt: number;
}

export interface Side {
  key: string;
  version: string;
  buildId: string;
}

export interface Line {
  addr: string;
  text: string;
  bytes: string;
  mark: boolean;
}

export interface How {
  /** pattern, file, same, code, near, around, uses, object, or empty where the place was not found. */
  by: string;
  alike: number | null;
  function: boolean;
  via: [string, string] | null;
  agree: [number, number] | null;
  into: string | null;
}

export interface PlaceView {
  op: string;
  outcome: string;
  old: string | null;
  new: string | null;
  path: boolean;
  inside: boolean;
  how: How;
  section: string | null;
  expect: string | null;
  oldBytes: string | null;
  newBytes: string | null;
  listed: '' | 'place' | 'uses';
  oldListing: Line[];
  newListing: Line[];
}

export interface CheatView {
  index: number;
  id: string;
  name: string;
  group: string | null;
  outcome: string;
  words: string;
  good: boolean;
  changes: boolean;
  fitBefore: boolean;
  fitAfter: boolean;
  reason: string;
  raw: boolean;
  places: PlaceView[];
}

export interface PortView {
  file: string;
  name: string;
  gameId: string;
  gameName: string | null;
  old: Side;
  new: Side;
  added: boolean;
  signed: boolean;
  cheats: CheatView[];
  before: number;
  fit: number;
  total: number;
}

export interface Target {
  path: string;
  exists: boolean;
  inPack: boolean;
}

export interface WriteRequest {
  run: string;
  take: boolean[];
  to: string;
  replace: boolean;
}

export interface Written {
  path: string;
  build: string;
  version: string;
  taken: number;
  fit: number;
  total: number;
}

export type Stage = 'read' | 'places' | 'check';

export interface PortProgress {
  run: string;
  attempt: number;
  stage: Stage;
  done: number;
  total: number;
}

/** The calls the Port screen makes; the window's are in api.ts, the tests bring their own. */
export interface Backend {
  file(source: Source): Promise<FileFacts>;
  main(path: string): Promise<MainFacts>;
  run(request: RunRequest): Promise<PortView>;
  stop(run: string): Promise<boolean>;
  forget(run: string): Promise<void>;
  target(run: string): Promise<Target>;
  write(request: WriteRequest): Promise<Written>;
  /** Hears `port-progress` events until the returned function is called. */
  listen(hear: (p: PortProgress) => void): Promise<() => void>;
}
