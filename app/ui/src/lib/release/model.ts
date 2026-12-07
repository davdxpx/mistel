import { baseName, cmpVersion, isMine, vWord } from '../library/model';
import type { Index, KeyInfo } from '../library/types';
import type { ChangeKind, Opened, PackFileInfo, Source } from './api';

/** What the Release screen shows, worked out from what the backend opened and the library: no window needed. */

/** A version that can stand for the one players have now. */
export interface Choice {
  source: Source;
  version: string | null;
  label: string;
  keyIds: string[];
}

const same = (a: Source, b: Source) => a.path === b.path && (a.inPack ?? null) === (b.inPack ?? null);

/**
 * The versions of the same id the player has: what Mistel released before, other copies in the library folders (also
 * inside packs), and the file itself where it was not changed since it was signed. Newest first; one per place.
 */
export function previousChoices(o: Opened, index: Index | null): Choice[] {
  const out: Choice[] = [];
  const add = (c: Choice) => {
    if (!out.some((x) => same(x.source, c.source))) out.push(c);
  };
  for (const h of o.history) {
    add({ source: h.source, version: h.version, keyIds: h.keyIds, label: `${vWord(h.version ?? '?')}, released with Mistel${h.date ? ` on ${h.date}` : ''}` });
  }
  if (o.unchanged && o.version) {
    add({ source: { path: o.path, inPack: null }, version: o.version, keyIds: o.keyIds, label: `${vWord(o.version)}, this ${o.pack ? 'pack' : 'file'} as it is` });
  }
  if (o.id && index) {
    if (o.pack) {
      for (const p of index.packs) {
        if (p.error || p.id !== o.id || p.path === o.path) continue;
        add({ source: { path: p.path, inPack: null }, version: p.file_version, keyIds: p.key_ids, label: `${vWord(p.file_version ?? '?')}, ${baseName(p.path)}` });
      }
    } else {
      for (const f of index.files) {
        if (f.error || f.id !== o.id || (!f.in_pack && f.path === o.path)) continue;
        const where = f.in_pack ? `in ${baseName(f.path)}` : baseName(f.path);
        add({ source: { path: f.path, inPack: f.in_pack }, version: f.file_version, keyIds: f.key_ids, label: `${vWord(f.file_version ?? '?')}, ${where}` });
      }
    }
  }
  // newest first; a version Mistel released goes before a copy of the same version elsewhere
  return out
    .map((c, i) => ({ c, i }))
    .sort((a, b) => cmpVersion(b.c.version ?? '0', a.c.version ?? '0') || a.i - b.i)
    .map((x) => x.c);
}

/** The version players have by default: the newest that has a version. */
export function defaultPrevious(choices: Choice[]): Choice | null {
  return choices.find((c) => c.version !== null) ?? null;
}

/** Packs of the player's own that hold a copy of this file: what "Also update a pack" offers. */
export function packsHolding(o: Opened, index: Index | null, own: KeyInfo[]): { path: string; name: string; from: string | null; to: string }[] {
  if (o.pack || !o.id || !index) return [];
  const seen = new Set<string>();
  const out: { path: string; name: string; from: string | null; to: string }[] = [];
  for (const f of index.files) {
    if (!f.in_pack || f.error || f.id !== o.id || seen.has(f.path)) continue;
    const pack = index.packs.find((p) => p.path === f.path);
    if (!pack || pack.error || !(isMine(pack.key_ids, own) || pack.signature === 'unsigned')) continue;
    seen.add(f.path);
    out.push({ path: f.path, name: baseName(f.path), from: pack.file_version, to: nextVersion(pack.file_version) });
  }
  return out.sort((a, b) => a.name.localeCompare(b.name));
}

/** The version after this one, as `mistel-core` counts: the last number plus one, "1" where there is none. */
export function nextVersion(v: string | null): string {
  if (!v || !/^\d+(\.\d+)*$/.test(v)) return '1';
  const parts = v.split('.');
  parts[parts.length - 1] = String(BigInt(parts[parts.length - 1]) + 1n);
  return parts.join('.');
}

/** A newer copy in the library of a file a pack holds: what a new version of the pack can take in. */
export interface TakeIn {
  path: string;
  name: string;
  from: string | null;
  to: string;
  source: Source;
}

export function takeIns(files: { path: string; from: Source; version: string | null; id: string | null }[], index: Index | null): TakeIn[] {
  if (!index) return [];
  const out: TakeIn[] = [];
  for (const f of files) {
    if (!f.id) continue;
    const newer = index.files
      .filter((x) => !x.in_pack && !x.error && x.id === f.id && x.file_version && cmpVersion(x.file_version, f.version ?? '0') > 0)
      .sort((a, b) => cmpVersion(b.file_version ?? '0', a.file_version ?? '0'))[0];
    if (newer && !(f.from.path === newer.path && !f.from.inPack)) {
      out.push({ path: f.path, name: newer.game_name ?? newer.name, from: f.version, to: newer.file_version!, source: { path: newer.path, inPack: null } });
    }
  }
  return out;
}

/** A pack's file as the screen lists it, from what was opened or added. */
export interface FileRow {
  path: string;
  from: Source;
  name: string;
  version: string | null;
  id: string | null;
  /** ok, or why it cannot go into the pack. */
  status: string;
}

export function rowsOf(files: PackFileInfo[]): FileRow[] {
  return files.map((f) => ({ path: f.path, from: f.source, name: f.name, version: f.version, id: f.id, status: f.status }));
}

/** The path a picked file gets in a pack: its name; a second file of that name gets a number before the extension. */
export function packPath(file: string, taken: string[]): string {
  const name = baseName(file);
  if (!taken.includes(name)) return name;
  const dot = name.toLowerCase().endsWith('.mncf') ? name.length - 5 : name.length;
  for (let n = 2; ; n++) {
    const p = `${name.slice(0, dot)}-${n}${name.slice(dot)}`;
    if (!taken.includes(p)) return p;
  }
}

export const KIND_WORD: Record<ChangeKind, string> = { added: 'Added', fixed: 'Fixed', renamed: 'Renamed', removed: 'Removed', changed: 'New copy' };
export const KIND_CLASS: Record<ChangeKind, string> = { added: 'st ok', fixed: 'st ok', renamed: 'st', removed: 'st bad', changed: 'st' };

/** The line under the title, about the version players have: "lumen-drift.mncf, now v4, signed by Mine". */
export function subline(o: Opened | null, previousVersion: string | null, previousKeyIds: string[], own: KeyInfo[]): string {
  if (!o) return 'A new pack of your cheat files';
  if (!previousVersion) return `${o.fileName}, ${o.version ? `${vWord(o.version)} in the file, ` : ''}no version players have picked`;
  const mine = own.filter((k) => previousKeyIds.includes(k.key_id)).map((k) => k.name);
  const by = !previousKeyIds.length ? 'not signed' : mine.length ? `signed by ${mine.join(' and ')}` : 'signed by a key that is not yours';
  return `${o.fileName}, now ${vWord(previousVersion)}, ${by}`;
}

export function signedWords(signature: string, keyIds: string[], signers: string[], own: KeyInfo[]): string {
  if (signature === 'unsigned') return 'not signed';
  if (signature === 'invalid') return 'its signature does not verify';
  if (signature === 'revoked') return 'signed by a revoked key';
  const mine = own.filter((k) => keyIds.includes(k.key_id)).map((k) => k.name);
  if (mine.length) return `signed by ${mine.join(' and ')}`;
  if (signers.length) return `signed by ${signers.join(' and ')}`;
  return 'signed by a key you do not know';
}
