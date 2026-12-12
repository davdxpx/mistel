import { reasonWords } from '../../editor/reasons';
import type { CheatRow, Device, Discovery, Found, InstallProgress, Installed, LogKind, LogLine, TestState } from './types';

/** What stands between the screen and a test, or that nothing does. */
export type Gate =
  | { kind: 'no-adb'; looked: string[] }
  | { kind: 'adb-error'; message: string }
  | { kind: 'no-device'; found: Found[] }
  | { kind: 'unauthorized' | 'offline' | 'no-permissions' | 'other-state' | 'not-answering' | 'no-peanuts'; device: Device }
  | { kind: 'release-only'; device: Device; app: Installed }
  | { kind: 'no-source'; device: Device; app: Installed }
  | { kind: 'ready'; device: Device; app: Installed };

/** The device the screen works with: the chosen one while it is listed, else the first ready one, else the first. */
export function pickDevice(d: Discovery | null, serial: string | null): Device | null {
  if (!d) return null;
  return d.devices.find((x) => x.serial === serial) ?? d.devices.find((x) => x.reach === 'ready') ?? d.devices[0] ?? null;
}

/** The Peanuts build: the chosen one where Mistel may use it (the test or developer build), else the first such. */
export function pickApp(device: Device | null, pkg: string | null): Installed | null {
  if (!device) return null;
  const usable = device.peanuts.filter((p) => p.usable);
  return usable.find((p) => p.package === pkg) ?? usable[0] ?? null;
}

export function gate(d: Discovery | null, serial: string | null, pkg: string | null, hasSource: boolean): Gate | null {
  if (!d) return null;
  if (!d.adb.path) return { kind: 'no-adb', looked: d.adb.looked };
  if (d.adb.error) return { kind: 'adb-error', message: d.adb.error };
  const device = pickDevice(d, serial);
  if (!device) return { kind: 'no-device', found: d.found };
  switch (device.reach) {
    case 'unauthorized': return { kind: 'unauthorized', device };
    case 'offline': return { kind: 'offline', device };
    case 'no-permissions': return { kind: 'no-permissions', device };
    case 'other': return { kind: 'other-state', device };
    default: break;
  }
  if (device.problem) return { kind: 'not-answering', device };
  const app = pickApp(device, pkg);
  if (!app) {
    const release = device.peanuts[0];
    return release ? { kind: 'release-only', device, app: release } : { kind: 'no-peanuts', device };
  }
  if (!hasSource) return { kind: 'no-source', device, app };
  return { kind: 'ready', device, app };
}

/** "AYN Thor" for a device: its model, else its serial. */
export function deviceName(d: Device): string {
  return d.model ?? d.serial;
}

/** The header's line about the device: "AYN Thor, Android 13, Peanuts Native test build". */
export function deviceLine(d: Device, app: Installed | null): string {
  const parts = [deviceName(d)];
  if (d.android) parts.push(`Android ${d.android}`);
  if (d.link === 'network') parts.push('over the network');
  if (app) parts.push(app.label);
  return parts.join(', ');
}

/** The heading above the cheats and the line beside it. */
export function gameHead(s: TestState, fps: number | null): { title: string; meta: string } {
  const name = s.file.gameName ?? s.file.gameId;
  const title = s.build?.version ? `${name} ${s.build.version}` : name;
  const parts = [s.file.version ? `${s.file.label} v${s.file.version}` : s.file.label];
  if (s.file.isPack) parts.push(`${s.file.files} ${s.file.files === 1 ? 'file' : 'files'}`);
  if (s.build) parts.push(`${s.fits} of ${s.total} cheats fit`);
  else parts.push('the version on the device is not known yet');
  if (fps !== null && s.game.running) parts.push(`${fps.toFixed(1)} fps`);
  return { title, meta: parts.join(', ') };
}

/** Whether the game of this state runs on the device now. */
export function runsHere(s: TestState): boolean {
  return s.game.running && s.game.titleId?.toUpperCase() === s.file.gameId.toUpperCase();
}

/** Why Start cannot be used now, in words; null when Peanuts can start the game (or has not said). */
export function startBlock(s: TestState): string | null {
  const name = s.file.gameName ?? s.file.gameId;
  if (runsHere(s) || !s.statusKnown) return null;
  if (s.game.running) return `Another game runs on the device (${s.game.name ?? s.game.titleId}): stop it there first.`;
  if (!s.library) return `Peanuts Native does not list ${name} on this device: add the game in Peanuts first.`;
  if (s.library.state !== 'ready') return `${name} is not built in Peanuts yet: build it there, then start it here.`;
  return null;
}

/** Whether the computer can switch cheats in the running game: unknown until the first try. */
export type Control = 'unknown' | 'missing' | 'ready';

/** What the device's log said last about a cheat, by its name in the device's file. */
export interface Live {
  text: string;
  off: boolean;
}

export function applyLog(live: Map<string, Live>, l: LogLine): void {
  if (!l.cheat) return;
  const was = live.get(l.cheat);
  // a turn-off stays until the file is loaded again; plain notes replace each other
  if (was?.off && !l.off) return;
  live.set(l.cheat, { text: aboutCheat(l.text), off: l.off });
}

/** What a log line says of its cheat, without the cheat's name the row shows already: `cheat "Name": write …` → `write …`. */
export function aboutCheat(text: string): string {
  const m = /^(?:\[RED\] )?cheats?:? "[^"]*":? (.*)$/.exec(text);
  return m ? m[1] : text;
}

/** The file was loaded again (a start, a reload): what the log said of single cheats is old. */
export function isLoadLine(l: LogLine): boolean {
  return l.kind === 'info' && l.text.startsWith('cheats:') && l.text.includes(': build ');
}

const ATMOSPHERE: Record<string, string> = {
  'atmosphere:too-many': "Peanuts' file holds 127 cheats, this one comes after them",
  'atmosphere:too-long': 'too much code for one cheat in Peanuts\' file',
  'atmosphere:too-big': "Peanuts' file would be larger than 64 KB",
  'atmosphere:module': 'the version names no main module',
  'atmosphere:run': "Peanuts' file has no cheats that run once or for a time",
  'atmosphere:monitor': "Peanuts' file has no monitors",
};

export function whyWords(reason: string): string {
  if (ATMOSPHERE[reason]) return ATMOSPHERE[reason];
  if (reason.startsWith('atmosphere:')) return "Peanuts' file cannot say what it does";
  if (reason.startsWith('runtime:unsupported')) return 'Peanuts cannot run it';
  return reasonWords(reason) || reason;
}

export type Tone = 'ok' | 'bad' | 'mute' | 'warn';

export interface RowView {
  on: boolean;
  disabled: boolean;
  /** The line under the name. */
  line: string;
  tone: Tone;
  /** The value column. */
  value: string;
  /** Why the switch cannot be used, for its title. */
  why: string | null;
}

export interface RowContext {
  /** The game of this file runs on the device. */
  running: boolean;
  control: Control;
  live: Map<string, Live>;
  /** The device's version of the game is known. */
  buildKnown: boolean;
  /** The device's folders could be read. */
  readable: boolean;
}

export function rowView(r: CheatRow, c: RowContext): RowView {
  const blocked = r.fit !== 'fits' || r.leftOut !== null;
  const live = r.key ? c.live.get(r.key) : undefined;
  const on = !blocked && r.on === true && !live?.off;
  const value = blocked || live?.off ? 'off' : r.value ?? (r.master ? 'on' : r.run !== 'on' ? r.run : '');
  const save = r.touchesSave ? ' Touches the save.' : '';
  let line: string;
  let tone: Tone;
  if (!c.buildKnown) {
    line = c.readable ? 'Not checked: start the game once so Peanuts knows its version' : "Not checked: the device's folders cannot be read";
    tone = 'mute';
  } else if (r.fit !== 'fits') {
    line = `Stays off: ${r.reason}, ${whyWords(r.reason)}`;
    tone = 'bad';
  } else if (r.leftOut) {
    line = `Stays off: ${whyWords(r.leftOut)}`;
    tone = 'bad';
  } else if (live?.off) {
    line = `${c.running ? 'Turned off by the game' : 'Turned off by the game in the last run'}: ${live.text}`;
    tone = 'bad';
  } else if (r.master) {
    line = 'Master code: always on';
    tone = 'ok';
  } else if (r.key === null) {
    line = c.running ? 'Not in the running game: Peanuts reads the new file at the next start' : 'Not in the game yet: push, then start the game';
    tone = 'mute';
  } else if (live && c.running) {
    line = live.text;
    tone = on ? 'ok' : 'mute';
  } else if (r.on === null) {
    line = 'Nothing tells yet whether it is on';
    tone = 'mute';
  } else {
    line = (on ? (c.running ? 'On' : 'On at the last start') : 'Off') + (r.run === 'once' ? '. Runs once when switched on.' : '.') + save;
    tone = on ? 'ok' : 'mute';
  }
  let why: string | null = null;
  if (r.master) why = 'A master code is always on';
  else if (blocked || live?.off) why = 'This cheat stays off on this version';
  else if (r.key === null) why = 'The running game does not have this cheat yet';
  else if (!c.running) why = 'Start the game to switch cheats';
  else if (c.control === 'missing') why = 'This Peanuts build cannot switch cheats from a computer: use the in-game panel';
  return { on, disabled: why !== null, line, tone, value, why };
}

/** "14:02" for a time in seconds since 1970. */
export function clock(s: number): string {
  const d = new Date(s * 1000);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

/** The line about Mistel's copy on the device, for the build the device runs (else the newest copy). */
export function pushLine(s: TestState): { text: string; tone: Tone } {
  const p = s.push;
  const mine = (s.build && p.builds.find((b) => b.build === s.build!.id)) ?? null;
  if (!p.there || !p.builds.some((b) => b.copy !== 'missing')) return { text: 'Not on the device yet', tone: 'mute' };
  if (!p.enabled) return { text: 'On the device, but switched off in Peanuts: switch the source on in its Cheats page', tone: 'warn' };
  if (s.build && (!mine || mine.copy === 'missing')) {
    return { text: `On the device, but without a file for ${s.build.version ?? s.build.id}`, tone: 'warn' };
  }
  const b = mine ?? p.builds.find((x) => x.copy !== 'missing')!;
  const when = b.written !== null ? ` (pushed ${clock(b.written)})` : '';
  switch (b.copy) {
    case 'same': return { text: `On the device, the same as yours${when}`, tone: 'ok' };
    case 'older': return { text: `On the device is an older copy${when}: your file changed since`, tone: 'warn' };
    case 'newer': return { text: `On the device is a newer copy${when} than your file`, tone: 'warn' };
    default: return { text: 'Not on the device yet', tone: 'mute' };
  }
}

/**
 * The test and developer builds play a start from Mistel on a copy of the save (DM_SAVE in their env file: Peanuts counts
 * both as test apps); other builds on the save.
 */
export function playsOnCopy(pkg: string | null | undefined): boolean {
  return pkg === 'dev.nxnative.android.test.peanuts' || pkg === 'dev.nxnative.android.peanutsdev';
}

/** The Save backup note: the copy the game plays on, or why there is none. */
export function saveNote(pkg: string | null | undefined, copyAt: number | null, touching: number | null): string {
  if (!pkg) return 'Shows here once a device with a Peanuts Native build is connected.';
  // without a file there is nothing to count
  const which =
    touching === null ? '' : touching === 0 ? 'No cheat of this file touches the save. ' : touching === 1 ? 'One cheat touches the save. ' : `${touching} cheats touch the save. `;
  if (!playsOnCopy(pkg)) return `${which}This build plays on the game's own save, and Peanuts takes no backup: copy the save first.`;
  if (copyAt !== null) return `Taken at ${clock(copyAt / 1000)}, before the game started: it plays on the copy, the save in Peanuts stays as it was.`;
  return `${which}Each start from here plays on a fresh copy of the save; the save in Peanuts stays as it was.`;
}

/** The colour of a log line, as the board's: facts grey, writes green, refusals vermilion. */
export function logColour(k: LogKind): string {
  return k === 'ok' ? 'var(--ok)' : k === 'warn' ? 'var(--bad)' : k === 'info' ? 'var(--ink3)' : 'var(--ink)';
}

/** The log the screen keeps: the newest lines, at most `max`. */
export function keep(lines: LogLine[], l: LogLine, max = 300): LogLine[] {
  const next = [...lines, l];
  return next.length > max ? next.slice(next.length - max) : next;
}

/** Where the active adb came from, for Settings › Devices. */
export function adbSourceLabel(chosen: string | null, adb: Discovery['adb'] | null | undefined): string {
  if (adb?.managed) return 'installed by Mistel';
  if (chosen) return 'chosen by you';
  if (adb?.path) return 'found on this computer';
  return 'not found';
}

/** Human-readable byte count for platform-tools download progress. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const mib = bytes / (1024 * 1024);
  if (mib >= 1) return `${mib.toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

/** Progress text and percentage (0..100 or null when indeterminate) for adb installation. */
export function installProgressLine(p: InstallProgress): { text: string; pct: number | null } {
  const pct = p.totalBytes && p.totalBytes > 0 ? Math.min(100, Math.round((p.doneBytes / p.totalBytes) * 100)) : null;
  if (p.stage === 'downloading') {
    const done = formatBytes(p.doneBytes);
    const total = p.totalBytes ? ` of ${formatBytes(p.totalBytes)}` : '';
    return { text: `Downloading Android Platform Tools (${done}${total})`, pct };
  }
  if (p.stage === 'extracting') {
    return { text: pct !== null ? `Extracting files (${pct}%)` : 'Extracting files', pct };
  }
  return { text: 'Verifying adb', pct: 100 };
}
