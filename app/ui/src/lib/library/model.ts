import type { Fit as Cell } from '../../components/FitCell.svelte';
import type { Copied, CopyState, FileEntry, FitState, Game, Index, KeyInfo, PackDetails, PackEntry } from './types';

/** What the Library and Packs screens show, worked out from a scan. Plain functions, so the tests need no window. */

export type Tab = 'all' | 'new' | 'port' | 'mine';
export type RowState = 'port' | 'new' | 'off' | 'none' | 'ok';

export interface Row {
  gameId: string;
  name: string;
  initials: string;
  cover: { bg: string; fg: string };
  file: FileEntry;
  /** The version the player plays: the newest one with a dump, else the newest one the files name. */
  version: string;
  buildId: string | null;
  fitting: number;
  total: number;
  signer: string;
  mine: boolean;
  state: RowState;
  stateText: string;
  /** A newer copy of the same file elsewhere in the library. */
  newer: FileEntry | null;
}

/** Cover colours, a dark tint with its light ink; a game always gets the same one. */
const COVERS: [string, string][] = [
  ['#2F4B3A', '#E7F0C4'], ['#7A3B2A', '#FCE3D6'], ['#24476B', '#DCE8F5'], ['#3D2F5C', '#E6E0F5'],
  ['#4E5A1E', '#EEF3D3'], ['#1F4F57', '#D9EEF0'], ['#6B4A16', '#F6E8CC'], ['#33363B', '#E4E6E8'],
];

export function cover(gameId: string): { bg: string; fg: string } {
  let h = 0;
  for (const c of gameId) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  const [bg, fg] = COVERS[h % COVERS.length];
  return { bg, fg };
}

export function initials(name: string): string {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const s = words.length > 1 ? words[0][0] + words[1][0] : (words[0] ?? '?').slice(0, 2);
  return s.toUpperCase();
}

/** Compares version words by their numbers: 1.10.0 after 1.9.2, v13 after v8. */
export function cmpVersion(a: string, b: string): number {
  const pa = a.match(/\d+/g)?.map(Number) ?? [];
  const pb = b.match(/\d+/g)?.map(Number) ?? [];
  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const d = (pa[i] ?? -1) - (pb[i] ?? -1);
    if (d) return d;
  }
  return a.localeCompare(b);
}

export const vWord = (v: string): string => (/^v/i.test(v) ? v : `v${v}`);
export const baseName = (p: string): string => p.split(/[\\/]/).pop() ?? p;
export const fileName = (f: FileEntry): string => baseName(f.in_pack ?? f.path);

/** Names more than one of the paths ends in, compared as Windows does (any case): copied into one folder they would
 * land on one file. */
export function sameNames(paths: string[]): string[] {
  const first = new Map<string, string>();
  const twice = new Set<string>();
  for (const p of paths) {
    const n = baseName(p);
    const k = n.toLowerCase();
    if (first.has(k)) twice.add(first.get(k)!);
    else first.set(k, n);
  }
  return [...twice];
}

const files = (n: number) => `${n} file${n === 1 ? '' : 's'}`;

/** What a copy of `total` items did, in words; `done` says what a finished copy did. */
export function copiedWords(r: Copied, total: number, done: string): string {
  if (r.stopped) return `Copy stopped after ${r.written} of ${files(total)}`;
  const was = (n: number) => (n === 1 ? 'it was' : 'they were');
  const parts = [done];
  if (r.kept.length) parts.push(`${r.kept.length} newer cop${r.kept.length === 1 ? 'y' : 'ies'} left as ${was(r.kept.length)}`);
  if (r.others.length) parts.push(`${files(r.others.length)} of the same name left as ${was(r.others.length)}`);
  return parts.join('; ');
}

export function isMine(keyIds: string[], own: KeyInfo[]): boolean {
  return keyIds.some((k) => own.some((o) => o.key_id === k));
}

export function signerOf(f: { signature: string; key_ids: string[]; authors?: string[] }, own: KeyInfo[]): string {
  if (isMine(f.key_ids, own)) return 'Mine';
  if (f.signature === 'unsigned') return 'Not signed';
  return f.authors?.[0] ?? `key ${f.key_ids[0]?.slice(0, 8) ?? ''}`.trim();
}

/** The versions of a game, oldest first. */
export function versionsOf(game: Game): { buildId: string; label: string; dump: boolean }[] {
  return game.versions
    .map((v) => ({ buildId: v.build_id, label: v.versions[0] ?? v.build_id.slice(0, 8), dump: !!v.dump }))
    .sort((a, b) => cmpVersion(a.label, b.label));
}

function counts(f: FileEntry, buildId: string | null): Record<FitState, number> & { known: boolean } {
  const c = { fits: 0, 'needs-port': 0, 'stays-off': 0, 'not-there': 0, known: false };
  const v = f.fits.find((x) => x.build_id === buildId);
  if (!v) return c;
  c.known = true;
  for (const x of v.cheats) c[x.state]++;
  return c;
}

/** One row per game: its main file (a file of its own before a copy in a pack, the newest first). */
export function rows(index: Index, own: KeyInfo[]): Row[] {
  const ok = index.files.filter((f) => !f.error);
  return index.games
    .map((game) => {
      const files = game.files.map((i) => index.files[i]);
      const file = [...files].sort(
        (a, b) => Number(!!a.in_pack) - Number(!!b.in_pack) || cmpVersion(b.file_version ?? '0', a.file_version ?? '0'),
      )[0];
      const vs = versionsOf(game);
      const mineV = [...vs].reverse().find((v) => v.dump) ?? vs[vs.length - 1];
      const buildId = mineV?.buildId ?? null;
      const version = mineV?.label ?? 'unknown';
      const c = counts(file, buildId);
      const newer =
        (file.id &&
          ok
            .filter((f) => f !== file && f.id === file.id && cmpVersion(f.file_version ?? '0', file.file_version ?? '0') > 0)
            .sort((a, b) => cmpVersion(b.file_version ?? '0', a.file_version ?? '0'))[0]) ||
        null;
      const name = game.name ?? file.game_name ?? game.game_id;
      let state: RowState = 'ok';
      let stateText = file.signature === 'unsigned' ? 'Fits, not signed' : 'Fits';
      if (c['needs-port']) {
        state = 'port';
        stateText = `Needs a port to ${version}`;
      } else if (newer) {
        state = 'new';
        stateText = `Version ${vWord(newer.file_version ?? '?')} ready`;
      } else if (!c.fits && c['stays-off']) {
        state = 'off';
        stateText = `Stays off on ${version}`;
      } else if (!c.fits && file.cheats.length) {
        state = 'none';
        stateText = `Nothing for ${version}`;
      }
      return {
        gameId: game.game_id,
        name,
        initials: initials(name),
        cover: cover(game.game_id),
        file,
        version,
        buildId,
        fitting: c.fits,
        total: file.cheats.length,
        signer: signerOf(file, own),
        mine: isMine(file.key_ids, own),
        state,
        stateText,
        newer,
      } satisfies Row;
    })
    .sort((a, b) => a.name.localeCompare(b.name));
}

export function inTab(r: Row, tab: Tab): boolean {
  return tab === 'all' || (tab === 'mine' ? r.mine : r.state === tab);
}

export function tabCounts(rs: Row[]): Record<Tab, number> {
  return { all: rs.length, new: rs.filter((r) => inTab(r, 'new')).length, port: rs.filter((r) => inTab(r, 'port')).length, mine: rs.filter((r) => r.mine).length };
}

/** The rows of a tab that match the filter words: game name or id, file name, or a cheat's name or id. */
export function filterRows(rs: Row[], tab: Tab, words: string): Row[] {
  const q = words.trim().toLowerCase();
  return rs.filter(
    (r) =>
      inTab(r, tab) &&
      (!q ||
        [r.name, r.gameId, fileName(r.file), ...r.file.cheats.flatMap((c) => [c.id, c.name ?? ''])].some((s) => s.toLowerCase().includes(q))),
  );
}

/** The selected game, kept while it is in view; otherwise the first row, or nothing. */
export function keepSelection(rs: Row[], sel: string | null): string | null {
  return rs.some((r) => r.gameId === sel) ? sel : (rs[0]?.gameId ?? null);
}

const CELL: Record<FitState, Cell> = { fits: 'ok', 'needs-port': 'warn', 'stays-off': 'bad', 'not-there': 'off' };

/** The fit grid: per game version, oldest first, one square per cheat of the file. */
export function grid(index: Index, r: Row): { label: string; checked: boolean; cells: Cell[]; names: string[] }[] {
  const game = index.games.find((g) => g.game_id === r.gameId);
  if (!game) return [];
  return versionsOf(game).map((v) => {
    const vf = r.file.fits.find((x) => x.build_id === v.buildId);
    const by = new Map(vf?.cheats.map((c) => [c.cheat, c]) ?? []);
    return {
      label: v.label,
      checked: !!vf?.checked,
      cells: r.file.cheats.map((c) => (by.get(c.id) ? CELL[by.get(c.id)!.state] : 'off')),
      names: r.file.cheats.map((c) => {
        const f = by.get(c.id);
        return `${c.name ?? c.id}${f?.reason ? `: ${f.reason}` : ''}`;
      }),
    };
  });
}

/** The words under the grid: what fits the player's version and what the rest needs. */
export function finding(r: Row): string {
  const c = counts(r.file, r.buildId);
  if (!r.total) return 'This file has no cheats.';
  const unchecked = c.known && !r.file.fits.find((x) => x.build_id === r.buildId)?.checked;
  const tail = unchecked ? ` Checked as far as the file goes; a dump of ${r.version} lets Mistel try every pattern.` : '';
  if (c['needs-port']) {
    const off = c['stays-off'] ? ` ${c['stays-off']} stay off.` : '';
    return `${c.fits} cheats already fit ${r.version}. The other ${c['needs-port']} need a port before they run.${off}${tail}`;
  }
  if (c['stays-off']) return `${c.fits} of ${r.total} cheats fit ${r.version}; ${c['stays-off']} stay off there.${tail}`;
  if (!c.known) return `The file names nothing for ${r.version}.`;
  return `Every cheat fits the version you play.${tail}`;
}

/** One word for several files at one place. */
export function placeState(states: CopyState[]): { text: string; cls: 'ok' | 'warn' | 'mute' } {
  if (states.length && states.every((s) => s === 'same')) return { text: 'Up to date', cls: 'ok' };
  if (states.some((s) => s === 'differs')) return { text: 'Older copy there', cls: 'warn' };
  if (states.some((s) => s === 'newer')) return { text: 'Newer copy there', cls: 'mute' };
  if (states.some((s) => s === 'same')) return { text: 'Some there', cls: 'warn' };
  return { text: 'Not yet', cls: 'mute' };
}

// Packs

export interface PackRow {
  pack: PackEntry;
  file: string;
  what: string;
  mine: boolean;
  /** A newer version of the same pack elsewhere in the library. */
  note: string;
}

export function packRows(index: Index, own: KeyInfo[]): PackRow[] {
  return index.packs
    .map((pack) => {
      const games = new Set(index.files.filter((f) => f.path === pack.path && f.in_pack && !f.error).map((f) => f.game_id)).size;
      const newer = index.packs.find(
        (p) => p !== pack && pack.id && p.id === pack.id && cmpVersion(p.file_version ?? '0', pack.file_version ?? '0') > 0,
      );
      const what = pack.error ? 'Cannot be read' : `${games} game${games === 1 ? '' : 's'}${pack.file_version ? `, ${vWord(pack.file_version)}` : ''}`;
      return { pack, file: baseName(pack.path), what, mine: isMine(pack.key_ids, own), note: newer ? `${vWord(newer.file_version ?? '?')} ready` : '' };
    })
    .sort((a, b) => a.file.localeCompare(b.file));
}

export interface PackFileRow {
  game: string;
  file: string;
  version: string;
  signer: string;
  fit: string;
  cell: Cell;
}

/** A pack's contents, each file against the version the player plays of its game. */
export function packFiles(details: PackDetails, index: Index, own: KeyInfo[]): PackFileRow[] {
  const all = rows(index, own);
  return details.files.map((pf) => {
    const entry = index.files.find((f) => f.path === details.path && f.in_pack === pf.path);
    const row = all.find((r) => r.gameId === pf.gameId);
    const signer = signerOf({ signature: pf.signature ?? 'unsigned', key_ids: pf.keyIds, authors: pf.authors }, own);
    const base = { game: pf.gameName ?? row?.name ?? pf.gameId ?? 'Unknown game', file: baseName(pf.path), version: pf.fileVersion ? vWord(pf.fileVersion) : '', signer };
    if (pf.status !== 'ok') return { ...base, fit: pf.status === 'hash' ? 'Hash does not match' : 'Missing in the pack', cell: 'bad' };
    if (entry?.error) return { ...base, fit: 'Cannot be read', cell: 'bad' };
    if (!entry || !row) return { ...base, fit: 'Not in your library folders', cell: 'off' };
    const c = counts(entry, row.buildId);
    if (!c.known) return { ...base, fit: 'Not your version', cell: 'off' };
    if (c['needs-port']) return { ...base, fit: `Needs a port to ${row.version}`, cell: 'warn' };
    return { ...base, fit: `Fits ${row.version}`, cell: 'ok' };
  });
}

/** Files of the player's whose copy in this pack is older: what a new version of the pack would take in. */
export function staleInPack(details: PackDetails, index: Index): { name: string; version: string }[] {
  return index.files
    .filter((f) => f.path === details.path && f.in_pack && f.id && !f.error)
    .flatMap((inPack) => {
      const own = index.files.find(
        (f) => !f.in_pack && !f.error && f.id === inPack.id && cmpVersion(f.file_version ?? '0', inPack.file_version ?? '0') > 0,
      );
      return own ? [{ name: own.game_name ?? own.name, version: vWord(own.file_version ?? '?') }] : [];
    });
}

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
