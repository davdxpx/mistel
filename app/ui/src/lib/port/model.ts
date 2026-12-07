import type { Fit } from '../../components/FitCell.svelte';
import { cmpVersion } from '../library/model';
import type { FileEntry, Index } from '../library/types';
import type { BuildFacts, CheatView, PlaceView, PortView, Side } from './types';

/**
 * What the Port screen shows of a port, worked out from what the Rust side found. Plain functions, so the tests need
 * no window.
 */

/** What the player decided for a cheat: take its new places, leave it as it was, or take them and fix it by hand. */
export type Decision = 'accept' | 'leave' | 'fix';
export type Decisions = Record<string, Decision>;

/** How a cheat that fits was found, or the port's problem with one that does not. */
export const KIND_WORDS: Record<string, string> = {
  pattern: 'Pattern still fits',
  code: 'By the code around it',
  data: 'By the code that uses it',
  'as-is': 'Fits as it is',
  changed: 'Code changed',
  'data-unused': 'In a memory pool',
  'not-found': 'Code not found',
  ambiguous: 'Code found twice',
  'no-pattern': 'Not unique before',
  'data-not-found': 'Its code not found',
  'data-ambiguous': 'Its code disagrees',
  'pattern-not-found': 'Pattern not found',
  'pattern-ambiguous': 'Pattern found twice',
  outside: 'Outside main',
  region: 'In a region',
  address: 'Fixed address',
  module: 'Other module',
  'no-offset': 'No old offset',
  invalid: 'Breaks the spec',
  raw: 'Raw code only',
};

const ORDER = Object.keys(KIND_WORDS);

/** The kind a cheat is filtered by: how its places were found, or the port's outcome where they were not. */
export function kindOf(c: CheatView): string {
  if (!c.good) return c.outcome;
  if (c.places.length && c.places.every((p) => p.outcome === 'pattern')) return 'pattern';
  if (!c.changes) return 'as-is';
  if (c.places.some((p) => p.how.by === 'uses' || p.how.by === 'object')) return 'data';
  return 'code';
}

export const kindFit = (kind: string): Fit => (['pattern', 'code', 'data', 'as-is'].includes(kind) ? 'ok' : 'bad');

/** The segment above the list: every kind there is, with its count, after All. */
export function kinds(v: PortView): { value: string; label: string; count: number; fit?: Fit }[] {
  const n = new Map<string, number>();
  for (const c of v.cheats) n.set(kindOf(c), (n.get(kindOf(c)) ?? 0) + 1);
  const present = [...n.keys()].sort((a, b) => rank(a) - rank(b));
  return [
    { value: 'all', label: 'All', count: v.cheats.length },
    ...present.map((k) => ({ value: k, label: KIND_WORDS[k] ?? k, count: n.get(k)!, fit: kindFit(k) })),
  ];
}

const rank = (k: string) => (ORDER.includes(k) ? ORDER.indexOf(k) : ORDER.length);

/** Whether the player can take the cheat's new places: it fits the new build, and the port changed it. */
export const canAccept = (c: CheatView): boolean => c.good && c.changes;
/** Whether leaving it out changes anything: a cheat the port did not change is the same either way. */
export const canLeave = (c: CheatView): boolean => c.changes;

/** Whether the written file takes the cheat's new places. Undecided cheats that fit are taken. */
export function takes(c: CheatView, d: Decision | undefined): boolean {
  if (d === 'fix') return c.changes;
  return c.good && c.changes && d !== 'leave';
}

export function takeList(v: PortView, d: Decisions): boolean[] {
  return v.cheats.map((c) => takes(c, d[c.id]));
}

/** Whether a runtime of the new build runs the cheat from the file as it will be written. */
export function fitsAfter(c: CheatView, d: Decision | undefined): boolean {
  if (!c.changes) return c.fitAfter;
  return takes(c, d) ? c.fitAfter : c.fitBefore;
}

/** The square of a cheat in the band before the port and in the band after it. */
export const beforeCell = (c: CheatView): Fit => (c.fitBefore ? 'ok' : 'warn');
export function afterCell(c: CheatView, d: Decision | undefined): Fit {
  if (fitsAfter(c, d)) return 'ok';
  return c.good && d === 'leave' ? 'off' : 'bad';
}

/** The cheats still waiting for a decision: those whose new places the player has not taken or left yet. */
export const undecided = (v: PortView, d: Decisions): CheatView[] => v.cheats.filter((c) => canAccept(c) && !d[c.id]);

/** The big number and the words under it. */
export function summary(v: PortView, d: Decisions): { fit: number; total: number; note: string } {
  const fit = v.cheats.filter((c) => fitsAfter(c, d[c.id])).length;
  const before = v.cheats.filter((c) => c.fitBefore);
  const how = before.length && before.every((c) => kindOf(c) === 'pattern') ? 'found their place by a pattern alone' : 'fit it before the port';
  const up = before.length ? `, up from ${before.length} that ${how}` : '';
  return { fit, total: v.cheats.length, note: `cheats will fit ${v.new.version}${up}` };
}

const short = (id: string) => id.slice(0, 8);

/** A version as the screen shows it: a build named by its whole build ID shows the start of it, as elsewhere. */
export const shownVersion = (version: string): string => (/^[0-9A-F]{16}$/i.test(version) ? short(version) : version);

/** The port with its versions as the screen shows them; the keys stay as the file has them. */
export function shorten(v: PortView): PortView {
  return { ...v, old: { ...v.old, version: shownVersion(v.old.version) }, new: { ...v.new, version: shownVersion(v.new.version) } };
}

/** The line under the title: the file (and the pack it is in) and the two mains. */
export function subLine(v: PortView, pack: string | null = null): string {
  const side = (s: Side) => `main of ${s.version} (${short(s.buildId)})`;
  return `${v.file}${pack ? ` in ${leaf(pack)}` : ''}, from ${side(v.old)} to ${side(v.new)}`;
}

/** What the main button does: add the new build, update it, or save the file beside its pack. */
export function writeWords(v: PortView, inPack: boolean): string {
  if (inPack) return 'Save the ported file';
  return v.added ? `Add ${v.new.version} to the file` : `Update ${v.new.version} in the file`;
}

/** The place a row and the inspector lead with: the first that went wrong, else the first. */
export function mainPlace(c: CheatView): PlaceView | undefined {
  const good = ['pattern', 'same', 'moved', 'has', 'region-fixed'];
  return c.places.find((p) => !good.includes(p.outcome)) ?? c.places[0];
}

/** The old or the new place in a row: an offset, "pattern", or "none" where the cheat has no place there. */
export function placeText(c: CheatView, side: 'old' | 'new'): string {
  const p = mainPlace(c);
  if (!p) return '';
  let t: string;
  if (p.outcome.startsWith('pattern')) t = 'pattern';
  else if (side === 'new' && !c.good) t = 'none';
  else t = (side === 'old' ? p.old : p.new) ?? 'none';
  return c.places.length > 1 ? `${t} +${c.places.length - 1}` : t;
}

const BAD: Record<string, string> = {
  changed: 'Code around it found, the instruction changed',
  'data-unused': 'No code uses it or the start of its object',
  'not-found': 'The code around it is not in the new build',
  ambiguous: 'The code around it is there more than once',
  'no-pattern': 'The code around it is not unique, even before',
  'data-not-found': 'The code that uses it is not in the new build',
  'data-ambiguous': 'The code that uses it gives other places',
  'pattern-not-found': 'Its pattern is not in the new build',
  'pattern-ambiguous': 'Its pattern is there more than once',
  outside: 'Its place is outside the old main',
  region: 'A region offset for each build: not ported',
  address: 'A fixed address: not ported',
  module: 'In a module other than main: not ported',
  'no-offset': 'No offset for the old build',
  invalid: 'It breaks a rule of the spec',
  raw: 'Only raw code, for the old build',
};

/** The first word of the instruction that gives a place in data its address: ldr, add, str. */
function giver(p: PlaceView): string {
  return p.newListing.find((l) => l.mark)?.text.split(' ')[0] ?? 'the code';
}

/** How the cheat's place was found, in one line. */
export function howText(c: CheatView, newVersion: string): string {
  if (!c.good) return BAD[c.outcome] ?? c.words;
  const p = mainPlace(c);
  if (!p) return 'Nothing in it has a place to port';
  switch (p.how.by) {
    case 'pattern':
      return 'Pattern found once';
    case 'file':
      return `The file has its place in ${newVersion}`;
    case 'same':
      return 'Same bytes at the same place';
    case 'code':
      return p.how.function ? 'Whole function matches' : `${p.how.alike} instructions around it match`;
    case 'near':
      return 'Same bytes within 1 KB';
    case 'around':
      return 'Code around it found';
    case 'uses':
      return `adrp and ${giver(p)} give the new address`;
    case 'object':
      return `Object starts ${p.how.into} before it`;
  }
  return p.outcome === 'region-fixed' ? 'A region place, the same in every build' : c.words;
}

/** The facts under the listing of one place. */
export function placeFacts(c: CheatView, p: PlaceView, old: Side, neu: Side): { k: string; v: string; cls?: string }[] {
  const out: { k: string; v: string; cls?: string }[] = [];
  const h = p.how;
  if (h.by === 'code' || h.by === 'around') out.push({ k: 'Instructions alike around it', v: h.function ? 'the whole function' : String(h.alike) });
  if (h.by === 'near' && h.via) out.push({ k: 'Code near it that finds it', v: `${h.via[0]} and ${h.via[1]}` });
  if (h.agree) out.push({ k: 'Code that uses the place', v: `${h.agree[0]} of ${h.agree[1]} tried agree` });
  if (h.by === 'object' && h.into) out.push({ k: 'Its object starts', v: `${h.into} before it` });
  if (h.by === 'pattern') out.push({ k: 'Pattern', v: 'found once in both' });
  if (p.path) out.push({ k: 'Pointer path after it', v: 'kept as it was' });
  if (p.expect) {
    const ok = p.newBytes === p.expect;
    if (p.new) out.push({ k: `Expect in ${neu.version}`, v: ok ? 'matches' : 'other bytes there', cls: ok ? 'ok' : 'bad' });
  }
  if (p.oldBytes) out.push({ k: `Bytes in ${old.version}`, v: p.oldBytes });
  if (p.newBytes && p.new) out.push({ k: `Bytes in ${neu.version}`, v: p.newBytes });
  if (!p.new && c.good === false) out.push({ k: `Place in ${neu.version}`, v: 'none', cls: 'bad' });
  return out;
}

/** Why a cheat that the port found still stays off in the new build, where it does. */
export function offNote(c: CheatView, newVersion: string): string | null {
  if (!c.good || c.fitAfter) return null;
  return `Its places are found, but it stays off in ${newVersion}: ${c.reason || 'refused'}.`;
}

/** The list as filtered, in file order. */
export function shown(v: PortView, kind: string): CheatView[] {
  return kind === 'all' ? v.cheats : v.cheats.filter((c) => kindOf(c) === kind);
}

/** The selection after a step of J or K through the shown list. */
export function step(list: CheatView[], sel: number, by: 1 | -1): number {
  if (!list.length) return sel;
  const at = list.findIndex((c) => c.index === sel);
  if (at < 0) return list[0].index;
  return list[Math.max(0, Math.min(list.length - 1, at + by))].index;
}

/** After a decision the selection moves on to the next cheat in the list, as on the board. */
export function next(list: CheatView[], sel: number): number {
  const at = list.findIndex((c) => c.index === sel);
  return at >= 0 && at + 1 < list.length ? list[at + 1].index : sel;
}

// ---- the setup: which file, from which version, to which

/** A cheat file the player can port: on its own or in a pack, with its game and builds. */
export interface FileChoice {
  key: string;
  path: string;
  inPack: string | null;
  label: string;
  gameId: string;
  gameName: string | null;
  builds: BuildFacts[];
}

export const choiceKey = (path: string, inPack: string | null): string => (inPack ? `${path}|${inPack}` : path);

const leaf = (p: string) => p.split(/[\\/]/).pop() || p;

export function choiceOf(f: FileEntry): FileChoice {
  return {
    key: choiceKey(f.path, f.in_pack),
    path: f.path,
    inPack: f.in_pack,
    label: f.in_pack ? `${leaf(f.in_pack)} in ${leaf(f.path)}` : leaf(f.path),
    gameId: f.game_id,
    gameName: f.game_name,
    builds: f.builds.map((b) => ({ key: b.key, version: b.version, main: b.main })),
  };
}

/** Every readable cheat file of the library, by game name and then file name. */
export function fileChoices(index: Index | null): FileChoice[] {
  return (index?.files ?? [])
    .filter((f) => !f.error)
    .map(choiceOf)
    .sort((a, b) => (a.gameName ?? a.gameId).localeCompare(b.gameName ?? b.gameId) || a.label.localeCompare(b.label));
}

/** One version of a game a port can start from or go to. */
export interface Version {
  buildId: string;
  /** The version players see, or the start of the build ID where nothing names it. */
  label: string;
  /** Whether the label is a version a file names (not the start of the build ID). */
  named: boolean;
  /** The dump folder with this version's main, where there is one. */
  dump: string | null;
  /** The file's build key for this version, where the file has it. */
  inFile: string | null;
}

/** Whether two build IDs name the same main: one is the start of the other, as the Switch platform reads them. */
export const sameBuild = (a: string, b: string): boolean => {
  const [x, y] = [a.toUpperCase(), b.toUpperCase()];
  return !!x && !!y && (x.startsWith(y) || y.startsWith(x));
};

/** The versions of a file's game: its builds, the versions the library knows of the game, and the dumps of it. */
export function versionsFor(index: Index | null, gameId: string, builds: BuildFacts[]): Version[] {
  const out: Version[] = [];
  const dumps = index?.dumps ?? [];
  const add = (buildId: string, label: string | null, inFile: string | null) => {
    const have = out.find((v) => sameBuild(v.buildId, buildId));
    if (have) {
      have.inFile ??= inFile;
      if (!have.named && label) Object.assign(have, { label, named: true });
      return;
    }
    const dump = dumps.find((d) => sameBuild(d.build_id, buildId))?.path ?? null;
    out.push({ buildId: buildId.toUpperCase(), label: label ?? short(buildId), named: !!label, dump, inFile });
  };
  for (const b of builds) if (b.main) add(b.main, b.version, b.key);
  const game = index?.games.find((g) => g.game_id === gameId.toUpperCase());
  for (const v of game?.versions ?? []) add(v.build_id, v.versions[0] ?? null, null);
  for (const d of dumps) if (d.game_id === gameId.toUpperCase()) add(d.build_id, null, null);
  return out.sort((a, b) => cmpVersion(a.label, b.label));
}

/** The version a word names: a label, a build key of the file, or the start of a build ID. */
export function versionNamed(versions: Version[], word: string): Version | null {
  const w = word.trim();
  if (!w) return null;
  return (
    versions.find((v) => v.inFile === w) ??
    versions.find((v) => v.label === w) ??
    versions.find((v) => /^[0-9a-f]{8,16}$/i.test(w) && sameBuild(v.buildId, w)) ??
    null
  );
}

/** The version to port from: the newest the file has with a dump, else the newest it has, never the one to port to. */
export function pickFrom(versions: Version[], to: Version | null): Version | null {
  const can = versions.filter((v) => v.inFile && !(to && sameBuild(v.buildId, to.buildId)));
  const dumped = can.filter((v) => v.dump);
  return dumped[dumped.length - 1] ?? can[can.length - 1] ?? null;
}

/** The version to port to where the player has not said: the newest with a dump that the file does not have. */
export function pickTo(versions: Version[]): Version | null {
  const can = versions.filter((v) => v.dump && !v.inFile);
  return can[can.length - 1] ?? null;
}

/** Why the setup cannot run yet, in the order the player fixes it; empty when it can. */
export interface Setup {
  file: FileChoice | null;
  from: Version | null;
  fromMain: { path: string; buildId: string | null } | null;
  to: Version | null;
  toMain: { path: string; buildId: string | null } | null;
}

export function blockers(s: Setup): string[] {
  const out: string[] = [];
  if (!s.file) return ['Pick a cheat file'];
  if (!s.from) out.push('Pick the version the file has');
  else if (!s.fromMain) out.push(`No dump of ${s.from.label} in your dump folders: add a dump folder or pick its main`);
  else if (s.fromMain.buildId && !sameBuild(s.fromMain.buildId, s.from.buildId))
    out.push(`The main you picked for ${s.from.label} is build ${short(s.fromMain.buildId)}, not ${short(s.from.buildId)}`);
  if (!s.to) out.push('Pick the version to port to');
  else if (!s.toMain) out.push(`No dump of ${s.to.label} in your dump folders: add a dump folder or pick its main`);
  else if (!s.toMain.buildId) out.push('The new main has no build ID: pick the main module of a dump');
  else if (s.to.buildId && !sameBuild(s.toMain.buildId, s.to.buildId))
    out.push(`The main you picked for ${s.to.label} is build ${short(s.toMain.buildId)}, not ${short(s.to.buildId)}`);
  const a = s.fromMain?.buildId ?? s.from?.buildId;
  const b = s.toMain?.buildId ?? s.to?.buildId;
  if (a && b && sameBuild(a, b)) out.push(`Both sides are build ${short(a)}: pick the version to port to`);
  return out;
}

/** A path as two places compare it: one kind of slash, no slash at the end, and on Windows (a drive or a share) no
 * case. */
export function pathKey(p: string): string {
  const n = p.replace(/\\/g, '/').replace(/\/+$/, '');
  return /^[a-z]:\//i.test(n) || n.startsWith('//') ? n.toLowerCase() : n;
}

export const samePath = (a: string, b: string): boolean => pathKey(a) === pathKey(b);

/** The tab of a port: one per file and version it goes to. */
export function tabKey(path: string, inPack: string | null, to: string): string {
  return `${inPack ? `${path}|${inPack}` : path} to ${to}`;
}

export function tabTitle(path: string, inPack: string | null, to: string): string {
  return `${inPack ? `${leaf(inPack)} in ${leaf(path)}` : leaf(path)}, port to ${to}`;
}

/** A name for the ported file beside the old one, for Save as. */
export function savedName(file: string, version: string): string {
  const stem = file.replace(/\.mncf$/i, '');
  const v = version.replace(/[^\p{L}\p{N}._-]+/gu, '-');
  return `${stem}-${v}.mncf`;
}

/** The text of a progress line. */
export function progressText(p: { stage: string; done: number; total: number } | null): string {
  if (!p) return 'Starting the port';
  if (p.stage === 'read') return `Reading the two main modules (${p.done} of ${p.total})`;
  if (p.stage === 'places') return `Finding the places of ${p.done} of ${p.total} cheats`;
  return 'Checking the cheats against the new build';
}

/** How far a run is, from 0 to 1, over its three stages. */
export function progressShare(p: { stage: string; done: number; total: number } | null): number {
  if (!p) return 0;
  const part = p.total ? p.done / p.total : 0;
  if (p.stage === 'read') return 0.1 * part;
  if (p.stage === 'places') return 0.1 + 0.8 * part;
  return 0.9 + 0.1 * part;
}
