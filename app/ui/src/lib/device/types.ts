/** What the Test screen gets from the Rust side (app/src-tauri/src/device/). */

export type Reach = 'ready' | 'unauthorized' | 'offline' | 'no-permissions' | 'other';
export type Link = 'usb' | 'network' | 'emulator';

export interface Installed {
  package: string;
  label: string;
  version: string | null;
  /** Its package says it is debuggable. */
  debuggable: boolean;
  /** The Peanuts Native test or developer build: the only builds Mistel sends anything to. */
  usable: boolean;
}

export interface Device {
  serial: string;
  reach: Reach;
  /** adb's own word for the state. */
  state: string;
  link: Link;
  maker: string | null;
  model: string | null;
  android: string | null;
  peanuts: Installed[];
  clockSkew: number | null;
  problem: string | null;
}

export interface Found {
  name: string;
  address: string;
  pairing: boolean;
}

export interface Discovery {
  adb: { path: string | null; version: string | null; managed: boolean; looked: string[]; error: string | null };
  devices: Device[];
  found: Found[];
}

export interface PairOutcome {
  paired: boolean;
  connected: boolean;
  address: string | null;
  message: string;
}

export type InstallStage = 'downloading' | 'extracting' | 'verifying';

export interface InstallProgress {
  stage: InstallStage;
  doneBytes: number;
  totalBytes: number | null;
}

export interface InstallResult {
  path: string;
  version: string | null;
}

export interface Target {
  serial: string;
  package: string;
  clockSkew: number | null;
}

export interface SourceRef {
  path: string;
  inPack: string | null;
}

export type FitState = 'fits' | 'needs-port' | 'stays-off' | 'not-there';

export interface CheatRow {
  file: number;
  id: string;
  name: string;
  group: string | null;
  run: string;
  master: boolean;
  touchesSave: boolean;
  value: string | null;
  fit: FitState;
  reason: string;
  leftOut: string | null;
  /** Its name in the device's file. */
  key: string | null;
  on: boolean | null;
}

export interface MonitorView {
  id: string;
  name: string;
  labels: string[];
}

export type CopyState = 'same' | 'older' | 'newer' | 'missing';

export interface SourceInfo {
  id: string;
  name: string;
  enabled: boolean;
  added: number | null;
  builds: [string, number][];
}

export interface TestState {
  file: {
    label: string;
    isPack: boolean;
    version: string | null;
    gameId: string;
    gameName: string | null;
    games: { id: string; name: string | null }[];
    files: number;
  };
  statusKnown: boolean;
  appVersion: string | null;
  game: { running: boolean; titleId: string | null; name: string | null; since: number | null; endedAs: string | null };
  library: { titleId: string; name: string | null; state: string | null; pack: string | null } | null;
  build: { id: string; version: string | null; from: 'pack' | 'last-start' } | null;
  fits: number;
  total: number;
  cheats: CheatRow[];
  monitors: MonitorView[];
  push: {
    sourceId: string;
    sourceName: string;
    there: boolean;
    enabled: boolean;
    builds: { build: string; copy: CopyState; written: number | null }[];
    others: SourceInfo[];
  };
  problem: string | null;
}

export interface Said {
  ok: boolean;
  error: string | null;
  message: string | null;
  /** The command is not in this Peanuts build. */
  missing: boolean;
  /** A start: the save the game plays on. */
  saveCopy: string | null;
  /** A start: the env file could not be put back yet, in words. */
  envLeft: string | null;
}

export type LogKind = 'info' | 'ok' | 'warn' | 'plain';

export interface LogLine {
  time: string;
  text: string;
  kind: LogKind;
  cheat: string | null;
  off: boolean;
  fps: number | null;
  show: boolean;
}
