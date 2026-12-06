/**
 * The Import screen's rules, without the window: what a dropped thing is in words, which game code each of its
 * sources is checked against, what it still needs before it converts, which sources become one file, and how the
 * result reads for each queue row.
 */
import type { Fit } from '../components/FitCell.svelte';
import type { BuildRow, CheatRow, DumpInfo, Found, JobResult, JobSource, Kind, Outcome, SourceFile } from './api';

export type Family = 'atmosphere' | 'patch' | 'mncf';

export function family(k: Kind): Family {
  return k === 'atmosphere' ? 'atmosphere' : k === 'mncf' ? 'mncf' : 'patch';
}

export const KIND_WORDS: Record<Kind, string> = {
  atmosphere: 'Atmosphère',
  ips: 'IPS',
  ips32: 'IPS32',
  pchtxt: 'IPSwitch',
  mncf: '.mncf',
};

/** Each build against its own dump (auto), against one dump the player picked (its path), or not at all (none). */
export type CodeChoice = string;
export const AUTO = 'auto';
export const NONE = 'none';

export interface Choices {
  code: CodeChoice;
  /** The version players see, for an item with one build; empty: what the name says. */
  version: string;
  /** The title ID, where neither the path nor the dumps say it. */
  gameId: string;
}

export const HEX16 = /^[0-9A-Fa-f]{16}$/;

function short(id: string): string {
  return id.slice(0, 16).toUpperCase();
}

/** Two build IDs name the same build: their first 16 digits agree. */
export function sameBuild(a: string, b: string): boolean {
  return short(a) === short(b);
}

/** The dump with a module of this build: main for Atmosphère files, any module for patch files. */
export function dumpFor(buildId: string, dumps: DumpInfo[], patch: boolean): { dump: DumpInfo; module: string } | null {
  for (const d of dumps) {
    const m = d.modules.find((x) => (patch || x.name === 'main') && sameBuild(x.buildId, buildId));
    if (m) return { dump: d, module: m.name };
  }
  return null;
}

export function mainOf(d: DumpInfo): string | null {
  return d.modules.find((m) => m.name === 'main')?.buildId ?? null;
}

/** The last part of a path, on Windows and Linux alike. */
export function baseName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** A row's second line: "Atmosphère, 61 cheats", "Folder: 3 files for 2 games, 120 cheats". */
export function whatOf(found: Found): string {
  if (found.error && !found.sources.length) return found.error;
  const src = found.sources;
  const count = src.reduce((n, s) => n + s.count, 0);
  const noun = (s: SourceFile, n: number) =>
    s.kind === 'ips' || s.kind === 'ips32' || s.kind === 'pchtxt' ? (n === 1 ? 'patch' : 'patches') : n === 1 ? 'cheat' : 'cheats';
  if (src.length === 1) {
    const s = src[0];
    const kind = s.sections ? `${KIND_WORDS[s.kind]} with EdiZon sections` : KIND_WORDS[s.kind];
    return `${kind}, ${s.count} ${noun(s, s.count)}`;
  }
  const games = new Set(src.map((s) => s.gameId ?? '?')).size;
  const head = { folder: 'Folder', zip: 'ZIP', pack: 'Pack', file: 'File' }[found.container];
  const files = `${src.length} files${games > 1 ? ` for ${games} games` : ''}`;
  return `${head}: ${files}, ${count} ${src.every((s) => family(s.kind) === 'patch') ? 'patches' : 'cheats'}`;
}

/** What a build is called in the select: its version where a source names one, else its build ID's start. */
function buildWords(s: SourceFile, version: string): string {
  return version || s.version || (s.buildId ? s.buildId.slice(0, 8) : 'this build');
}

/** The choices of the "Game code to check against" select for one queue row. */
export function codeChoices(found: Found, choices: Choices, dumps: DumpInfo[]): { value: string; label: string }[] {
  if (!found.sources.length) return [];
  const src = found.sources.filter((s) => s.kind !== 'mncf');
  if (!src.length) return [{ value: NONE, label: '.mncf files are read as they are' }];
  const out: { value: string; label: string }[] = [];
  const known = src.filter((s) => s.buildId);
  if (known.length) {
    const one = src.length === 1 ? choices.version : '';
    const has = known.filter((s) => dumpFor(s.buildId!, dumps, family(s.kind) === 'patch'));
    // the module the dumps give the patch files (main, subsdk0 and so on), where they all name the same one
    const modules = new Set(has.map((s) => dumpFor(s.buildId!, dumps, family(s.kind) === 'patch')!.module));
    const module = modules.size === 1 ? [...modules][0] : 'the modules';
    const names = (list: SourceFile[]) => list.map((s) => buildWords(s, one)).join(', ');
    let label: string;
    if (has.length === known.length) label = `${module} of ${names(has)}, from the dumps folder`;
    else if (has.length) label = `${module} of ${names(has)} from the dumps folder; ${names(known.filter((s) => !has.includes(s)))} as written`;
    else label = `No dump of ${names(known)} in the dumps folders yet`;
    out.push({ value: AUTO, label });
  }
  if (known.length < src.length) {
    if (!known.length) out.push({ value: AUTO, label: 'Pick the dump of its version' });
    const game = found.sources.find((s) => s.gameId)?.gameId ?? (choices.gameId || null);
    for (const d of dumps) {
      const main = mainOf(d);
      if (!main || (game && d.gameId && d.gameId !== game.toUpperCase())) continue;
      out.push({ value: d.path, label: `main ${main.slice(0, 8)}${d.gameId ? ` of ${d.gameId}` : ''}, from the dumps folder` });
    }
  }
  out.push({ value: NONE, label: 'None: keep cheats as written' });
  return out;
}

export interface Resolved {
  sources: JobSource[];
  /** The title ID of each source. */
  games: (string | null)[];
  /** What the row still needs before it converts, in words; null when it can. */
  need: string | null;
}

/** Each source of a row with its build, version, game and dump, as the player's choices and the dumps say. */
export function resolve(found: Found, choices: Choices, dumps: DumpInfo[]): Resolved {
  const out: Resolved = { sources: [], games: [], need: null };
  const needs: string[] = [];
  const plain = found.sources.filter((s) => s.kind !== 'mncf');
  const picked = choices.code !== AUTO && choices.code !== NONE ? dumps.find((d) => d.path === choices.code) ?? null : null;
  const typed = choices.gameId.trim().toUpperCase();
  if (typed && !HEX16.test(typed)) needs.push('A title ID is 16 hexadecimal digits');
  for (const s of found.sources) {
    if (s.kind === 'mncf') {
      out.sources.push({ file: s, buildId: null, version: null, dump: null, module: null });
      out.games.push(s.gameId);
      continue;
    }
    const patch = family(s.kind) === 'patch';
    let buildId = s.buildId;
    let dump: DumpInfo | null = null;
    let module: string | null = null;
    if (picked && (!buildId || picked.modules.some((m) => (patch || m.name === 'main') && sameBuild(m.buildId, buildId!)))) {
      dump = picked;
      const m = buildId ? picked.modules.find((x) => (patch || x.name === 'main') && sameBuild(x.buildId, buildId!)) : null;
      module = m?.name ?? 'main';
      buildId = buildId ?? mainOf(picked);
    } else if (choices.code !== NONE && buildId) {
      const hit = dumpFor(buildId, dumps, patch);
      if (hit) ({ dump, module } = hit);
    }
    if (!buildId && !patch) needs.push('Pick the game code it is for: its name does not say the build');
    if (patch && !dump) {
      needs.push(
        choices.code === NONE
          ? 'Patch files need the game code they patch'
          : `Add the dump of ${s.buildId ? s.buildId.slice(0, 8) : 'its build'}: a patch needs the code it patches`,
      );
    }
    const game = typed || s.gameId || dump?.gameId || found.sources.find((x) => x.gameId)?.gameId || null;
    if (!game) needs.push('Name the title ID: the path does not say it');
    const version = plain.length === 1 && choices.version.trim() ? choices.version.trim() : s.version;
    out.sources.push({ file: s, buildId: buildId ?? null, version, dump: dump?.path ?? null, module: patch ? module : null });
    out.games.push(game);
  }
  out.need = needs[0] ?? null;
  return out;
}

/** A row's sources, ready to plan. */
export interface Plannable {
  id: number;
  resolved: Resolved;
}

export interface Ref {
  item: number;
  index: number;
}

/** Sources that become one file. */
export interface PlannedJob {
  /** The row whose result it is; the others were merged in. */
  owner: number;
  items: number[];
  sources: JobSource[];
  refs: Ref[];
  gameId: string;
  family: Family;
}

function buildOf(s: JobSource): string | null {
  return s.buildId ?? s.file.buildId;
}

/**
 * The files the rows make. With merge, every Atmosphère source of a game goes into one file, and every patch file of
 * a game into another, unless a file of the same build is in it already (two files for one build cannot be one);
 * without, each source makes its own file. A `.mncf` file is read on its own.
 */
export function plan(items: Plannable[], merge: boolean): PlannedJob[] {
  const jobs: PlannedJob[] = [];
  for (const it of items) {
    it.resolved.sources.forEach((s, index) => {
      const fam = family(s.file.kind);
      const gameId = (it.resolved.games[index] ?? '').toUpperCase();
      const build = buildOf(s);
      const fits = (j: PlannedJob) =>
        merge &&
        fam !== 'mncf' &&
        j.family === fam &&
        j.gameId === gameId &&
        !(fam === 'atmosphere' && j.sources.some((x) => build && buildOf(x) && sameBuild(buildOf(x)!, build)));
      let job = jobs.find(fits);
      if (!job) {
        job = { owner: it.id, items: [], sources: [], refs: [], gameId, family: fam };
        jobs.push(job);
      }
      if (!job.items.includes(it.id)) job.items.push(it.id);
      job.sources.push(s);
      job.refs.push({ item: it.id, index });
    });
  }
  return jobs;
}

/** The four things a cheat can become, as the result strip and the segment show them. */
export type ResultKind = 'pattern' | 'build' | 'raw' | 'restore';

export const RESULT_KINDS: { kind: ResultKind; label: string; fit: Fit }[] = [
  { kind: 'pattern', label: 'Pattern', fit: 'ok' },
  { kind: 'build', label: 'Offsets per version', fit: 'warn' },
  { kind: 'raw', label: 'Kept as written', fit: 'bad' },
  { kind: 'restore', label: 'Left out', fit: 'off' },
];

export function kindOf(o: Outcome): ResultKind {
  return o === 'unreadable' ? 'restore' : o;
}

export function fitOf(o: Outcome): Fit {
  return RESULT_KINDS.find((k) => k.kind === kindOf(o))!.fit;
}

/** The builds of a result that a row's sources made. */
export function buildsOf(data: JobResult, refs: Ref[], item: number): BuildRow[] {
  const mine = refs.flatMap((r, i) => (r.item === item ? [i] : []));
  return data.builds.filter((b) => b.sources.some((s) => mine.includes(s)));
}

/** The result's rows about a queue row's own sources: their builds, and the rows about every build. */
export function rowsOf(data: JobResult, refs: Ref[], item: number): CheatRow[] {
  const keys = new Set(buildsOf(data, refs, item).map((b) => b.key));
  return data.cheats.filter((c) => c.build === '' || keys.has(c.build));
}

export function counts(rows: CheatRow[]): Record<ResultKind, number> {
  const n: Record<ResultKind, number> = { pattern: 0, build: 0, raw: 0, restore: 0 };
  for (const r of rows) n[kindOf(r.outcome)]++;
  return n;
}

function list(words: string[]): string {
  return words.length <= 1 ? (words[0] ?? '') : `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`;
}

/** The line under the segment: what the chosen kind means for these cheats. */
export function kindHelp(kind: ResultKind | 'all', n: Record<ResultKind, number>, builds: BuildRow[], mncf: boolean): string {
  const versions = list(builds.map((b) => b.version));
  const total = n.pattern + n.build + n.raw + n.restore;
  switch (kind) {
    case 'all': {
      if (!total) return 'No cheats.';
      const head = `${n.pattern} of ${total} cheats now work on any game version that keeps their code.`;
      const port = n.build ? ` ${n.build} more follow with a port.` : '';
      const raw = n.raw ? ` ${n.raw} run${n.raw === 1 ? 's' : ''} only on ${versions || 'the version it was made for'}.` : '';
      return head + port + raw;
    }
    case 'pattern':
      return 'Finds its own place in any game version, as long as the pattern is found once and the bytes are there.';
    case 'build':
      return 'Fixed places for each known version. Port moves them to a new one.';
    case 'raw':
      return mncf
        ? 'Atmosphère code only: it runs on the versions it names.'
        : `Atmosphère code Mistel cannot read into parts. It runs, but only on ${versions || 'its own version'}.`;
    case 'restore':
      return 'Not in the file: an entry that only puts back the original code, or one whose code does not read.';
  }
}

/** The file's name without .mncf: the row's name without its extension and version, else the game. */
export function stemFor(name: string, data: Pick<JobResult, 'gameName' | 'gameId'>): string {
  let s = baseName(name).replace(/\.(txt|zip|mncp|mncf|pchtxt|ips32|ips)$/i, '');
  s = s.replace(/\s*\(?v?\d+(\.\d+){1,3}\)?/i, '').replace(/[\s_-]+$/, '').trim();
  if (!s || HEX16.test(s) || /^[0-9A-Fa-f]{16,64}$/.test(s)) return data.gameName || data.gameId;
  return s;
}

/** The title inside a converted file: the row's name where it says more than a build ID. */
export function titleFor(name: string): string | null {
  const s = stemFor(name, { gameName: null, gameId: '' });
  return s ? s : null;
}
