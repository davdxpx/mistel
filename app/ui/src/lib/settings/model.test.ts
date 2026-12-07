import { describe, expect, it } from 'vitest';
import type { FileEntry, Index, PackEntry } from '../library/types';
import { DEFAULT_SETTINGS, type KeyRow } from './api';
import { backupName, defaultKeys, findSections, handover, keyLabel, keyState, navHint, passphraseProblem, signsWords } from './model';

// Made-up keys: Mine hands over to Mine 2027; Old is retired.
const key = (name: string, kid: string, state: string, next: string | null = null, hasSecret: boolean | null = true): KeyRow => ({
  name, key_id: kid, public: 'AAAA', created: '2026-11-30', state, next, hasSecret,
});
const OLD = key('Old', '00000000000000aa', 'retired');
const MINE = key('Mine', '7f3a00000000c21e', 'handing-over', 'b9040000000011d0');
const NEW = key('Mine 2027', 'b9040000000011d0', 'active');

const file = (path: string, keyIds: string[], version = '1', inPack: string | null = null): FileEntry => ({
  path, in_pack: inPack, modified: 0, size: 1, error: null, name: path, game_id: '0100000000ABC000', game_name: null,
  file_version: version, id: `example.org/${path}`, authors: [], signature: 'verified', key_ids: keyIds, cheats: [], builds: [],
  warnings: [], fits: [],
});
const pack = (path: string, keyIds: string[]): PackEntry => ({
  path, modified: 0, size: 1, error: null, name: path, id: null, file_version: '3', signature: 'verified', key_ids: keyIds, files: [],
});
const index = (files: FileEntry[], packs: PackEntry[] = []): Index => ({ games: [], files, packs, dumps: [], problems: [] });

describe('settings model', () => {
  it('finds sections by any of their words', () => {
    expect(findSections('')).toHaveLength(8);
    expect(findSections('passphrase')).toEqual(['keys']);
    expect(findSections('DUMPS')).toEqual(['folders']);
    expect(findSections('dumps keys')).toEqual([]);
    expect(findSections('  contrast  ')).toEqual(['look']);
  });

  it('says each key state in words', () => {
    const all = [OLD, MINE, NEW];
    expect(keyState(MINE, all)).toEqual({ text: 'Handing over to Mine 2027', cls: 'warn' });
    expect(keyState(NEW, all)).toEqual({ text: 'Used for new releases', cls: 'ok' });
    expect(keyState(OLD, all).cls).toBe('mute');
    expect(keyState({ ...NEW, hasSecret: false }, all).text).toBe('No secret on this computer');
    expect(keyState({ ...NEW, hasSecret: null }, all)).toEqual({ text: 'Signs once the keychain answers', cls: 'warn' });
    expect(keyState({ ...NEW, state: 'revoked', hasSecret: false }, all).text).toBe('Revoked');
    expect(keyLabel(MINE.key_id)).toBe('ed25519 7f3a…c21e');
  });

  it('counts what a key signed and how far a hand-over is', () => {
    const idx = index(
      [file('lumen-drift.mncf', [MINE.key_id, NEW.key_id], '5'), file('pocket-atlas.mncf', [MINE.key_id]), file('in.mncf', [MINE.key_id], '1', 'p.mncf')],
      [pack('favourites.mncp', [MINE.key_id])],
    );
    expect(signsWords(MINE.key_id, idx)).toBe('2 files, 1 pack');
    expect(signsWords(NEW.key_id, idx)).toBe('1 file');
    expect(signsWords(OLD.key_id, idx)).toBe('Nothing yet');
    const h = handover([OLD, MINE, NEW], idx)!;
    expect(h.to.name).toBe('Mine 2027');
    expect(h.done).toBe(1);
    expect(h.rows.map((r) => [r.file, r.ver, r.done])).toEqual([
      ['lumen-drift.mncf', 'v5', true],
      ['favourites.mncp', 'v3', false],
      ['pocket-atlas.mncf', 'v1', false],
    ]);
    expect(handover([NEW], idx)).toBeNull();
  });

  it('picks the keys a runtime wants by default', () => {
    const all = [OLD, MINE, NEW];
    // the version players have is signed with Mine, which hands over: both
    expect(defaultKeys(all, [MINE.key_id])).toEqual([MINE.key_id, NEW.key_id]);
    // a first version: the newest key, with the one handing over to it
    expect(defaultKeys(all, null)).toEqual([MINE.key_id, NEW.key_id]);
    // signed by someone else: none of ours
    expect(defaultKeys(all, ['ffffffffffffffff'])).toEqual([]);
    // a key without its secret here, or with a keychain that does not answer, signs nothing
    expect(defaultKeys([{ ...NEW, hasSecret: false }], null)).toEqual([]);
    expect(defaultKeys([{ ...NEW, hasSecret: null }], null)).toEqual([]);
    expect(defaultKeys([OLD], null)).toEqual([]);
  });

  it('names backups plainly and checks passphrases', () => {
    expect(backupName('Mine 2027', 'mistel-key')).toBe('Mine-2027.mistel-key');
    expect(backupName('../..', 'pub')).toBe('key.pub');
    expect(backupName('Ünïcode key', 'pub')).toBe('Ünïcode-key.pub');
    expect(passphraseProblem('short', 'short')).toBe('At least 8 characters');
    expect(passphraseProblem('correct horse', 'correct hors')).toBe('The two do not match');
    expect(passphraseProblem('correct horse', 'correct horse')).toBeNull();
  });

  it('gives the nav its hints', () => {
    const c = { settings: { ...DEFAULT_SETTINGS }, keys: [OLD, MINE, NEW], devices: 1, theme: 'light', version: '0.1.0' };
    expect(navHint('keys', c)).toBe('2');
    expect(navHint('devices', c)).toBe('1 connected');
    expect(navHint('folders', c)).toBe('none yet');
    expect(navHint('folders', { ...c, settings: { ...DEFAULT_SETTINGS, folders: ['a'], dumpFolders: ['b'] } })).toBe('dumps, library');
    expect(navHint('about', c)).toBe('0.1.0');
  });
});
