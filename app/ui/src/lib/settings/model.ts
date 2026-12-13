import { baseName, vWord } from '../library/model';
import type { Index } from '../library/types';
import type { KeyRow, Settings } from './api';

/** What the Settings screen shows, worked out from the keys, the library and the settings: no window needed. */

export type SectionId = 'general' | 'folders' | 'engines' | 'devices' | 'keys' | 'runtimes' | 'updates' | 'look' | 'about';

/** The sections in the order of the board, with the words "Find a setting" looks for. */
export const SECTIONS: { id: SectionId; label: string; words: string }[] = [
  { id: 'general', label: 'General', words: 'name author your name new pack' },
  { id: 'folders', label: 'Folders', words: 'library cheat files dumps dump folders released versions output new packs save' },
  { id: 'engines', label: 'Engines and keys', words: 'recomp engine peanuts native igawa prod.keys firmware importer nximport python work folder setup' },
  { id: 'devices', label: 'Devices', words: 'adb device thor phone usb connected peanuts test' },
  { id: 'keys', label: 'Signing keys', words: 'key keys sign signature new key copy public backup back up passphrase restore import revoke hand over rotate retire trust trusted authors unknown keychain credential manager secret service' },
  { id: 'runtimes', label: 'Runtimes and export', words: 'places cheats run sd card device cheats folder export copy targets atmosphere' },
  { id: 'updates', label: 'Updates', words: 'update updates version new release check install' },
  { id: 'look', label: 'Look', words: 'look theme light contrast density compact comfortable motion animation reduced text size zoom' },
  { id: 'about', label: 'About', words: 'about version licence license gpl mit format mncf folders data' },
];

/** The sections whose label or words hold every word of the query. */
export function findSections(query: string): SectionId[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return SECTIONS.map((s) => s.id);
  return SECTIONS.filter((s) => {
    const hay = `${s.label} ${s.words}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  }).map((s) => s.id);
}

export const shortId = (kid: string): string => (kid.length > 8 ? `${kid.slice(0, 4)}…${kid.slice(-4)}` : kid);
export const keyLabel = (kid: string): string => `ed25519 ${shortId(kid)}`;

export type Tone = 'ok' | 'warn' | 'bad' | 'mute';

/** A key's state in words, as the key table shows it. */
export function keyState(k: KeyRow, all: KeyRow[]): { text: string; cls: Tone } {
  if (k.state === 'revoked') return { text: 'Revoked', cls: 'bad' };
  if (k.state === 'retired') return { text: 'Retired, signs nothing', cls: 'mute' };
  if (!k.keychain) return { text: 'Signs once the keychain answers', cls: 'warn' };
  if (k.state === 'handing-over') {
    const to = all.find((o) => o.key_id === k.next);
    return { text: `Handing over to ${to?.name ?? 'a new key'}`, cls: 'warn' };
  }
  return { text: 'Used for new releases', cls: 'ok' };
}

/** Whether a key can sign now: it signs at all and the keychain answers. A secret missing from the keychain is said
 * when it is used. */
export const signable = (k: KeyRow): boolean => (k.state === 'active' || k.state === 'handing-over') && k.keychain;

/** What a key signed among the library's files and packs: "4 files, 1 pack". */
export function signsWords(kid: string, index: Index | null): string {
  if (!index) return '';
  const files = index.files.filter((f) => !f.in_pack && !f.error && f.key_ids.includes(kid)).length;
  const packs = index.packs.filter((p) => !p.error && p.key_ids.includes(kid)).length;
  if (!files && !packs) return 'Nothing yet';
  const n = (x: number, one: string) => `${x} ${one}${x === 1 ? '' : 's'}`;
  return [files ? n(files, 'file') : '', packs ? n(packs, 'pack') : ''].filter(Boolean).join(', ');
}

export interface HandoverRow {
  file: string;
  path: string;
  ver: string;
  done: boolean;
}

/** A hand-over going on: the old key, the new one, and each file or pack the old key signed with where it stands. */
export function handover(all: KeyRow[], index: Index | null): { from: KeyRow; to: KeyRow; rows: HandoverRow[]; done: number } | null {
  const from = all.find((k) => k.state === 'handing-over');
  const to = from && all.find((k) => k.key_id === from.next);
  if (!from || !to) return null;
  const rows: HandoverRow[] = [];
  for (const f of index?.files ?? []) {
    if (f.in_pack || f.error || !f.key_ids.includes(from.key_id)) continue;
    rows.push({ file: baseName(f.path), path: f.path, ver: f.file_version ? vWord(f.file_version) : '', done: f.key_ids.includes(to.key_id) });
  }
  for (const p of index?.packs ?? []) {
    if (p.error || !p.key_ids.includes(from.key_id)) continue;
    rows.push({ file: baseName(p.path), path: p.path, ver: p.file_version ? vWord(p.file_version) : '', done: p.key_ids.includes(to.key_id) });
  }
  rows.sort((a, b) => Number(b.done) - Number(a.done) || a.file.localeCompare(b.file));
  return { from, to, rows, done: rows.filter((r) => r.done).length };
}

/**
 * The keys a new version is signed with by default: the player's keys that signed the version players have, each with
 * the key it hands over to; for a first or unsigned version, the newest key used for new releases, with the key
 * handing over to it.
 */
export function defaultKeys(all: KeyRow[], previousKeyIds: string[] | null): string[] {
  const ok = all.filter(signable);
  const withNext = (ids: string[]) => {
    const out = new Set(ids);
    for (const id of ids) {
      const k = ok.find((x) => x.key_id === id);
      if (k?.state === 'handing-over' && k.next && ok.some((x) => x.key_id === k.next)) out.add(k.next);
    }
    return ok.filter((k) => out.has(k.key_id)).map((k) => k.key_id);
  };
  if (previousKeyIds?.length) return withNext(ok.filter((k) => previousKeyIds.includes(k.key_id)).map((k) => k.key_id));
  const newest = [...ok].reverse().find((k) => k.state === 'active');
  if (!newest) return [];
  const before = ok.filter((k) => k.state === 'handing-over' && k.next === newest.key_id).map((k) => k.key_id);
  return ok.filter((k) => before.includes(k.key_id) || k.key_id === newest.key_id).map((k) => k.key_id);
}

/** The short words beside each section in the nav, as the board has them. */
export function navHint(
  id: SectionId,
  c: { settings: Settings; keys: KeyRow[]; devices: number | null; theme: string; version: string | null; activeEngine?: string | null },
): string {
  switch (id) {
    case 'general':
      return c.settings.author;
    case 'folders': {
      const parts = [c.settings.dumpFolders.length ? 'dumps' : '', c.settings.folders.length ? 'library' : ''].filter(Boolean);
      return parts.length ? parts.join(', ') : 'none yet';
    }
    case 'engines':
      return c.activeEngine ?? 'peanuts';
    case 'devices':
      return c.devices === null ? '' : `${c.devices} connected`;
    case 'keys':
      return c.keys.length ? String(c.keys.filter((k) => k.state !== 'revoked' && k.state !== 'retired').length) : '';
    case 'runtimes':
      return c.settings.targets.length ? `${c.settings.targets.length} place${c.settings.targets.length === 1 ? '' : 's'}` : '';
    case 'updates':
      return 'at start';
    case 'look':
      return c.theme === 'contrast' ? 'contrast' : 'light';
    case 'about':
      return c.version ?? '';
  }
}

/** The name of a backup file of a key: plain letters, so every system can write it. */
export function backupName(keyName: string, ext: 'mistel-key' | 'pub'): string {
  const stem = keyName.replace(/[^\p{L}\p{N}_-]+/gu, '-').replace(/^-+|-+$/g, '') || 'key';
  return `${stem}.${ext}`;
}

/** Why a backup passphrase cannot be used yet, or null. */
export function passphraseProblem(a: string, b: string): string | null {
  if ([...a].length < 8) return 'At least 8 characters';
  if (a !== b) return 'The two do not match';
  return null;
}
