import type { KeyInfo, Target } from '../library/types';

/** The serde types of the Settings commands (app/src-tauri/src/settings.rs) and the calls the window makes. */

export interface Settings {
  folders: string[];
  dumpFolders: string[];
  targets: Target[];
  /** Where Release puts new packs and copies of released versions first. */
  outputFolder: string | null;
  /** The player's name, for the authors of a new pack. */
  author: string;
  /** Ask before cheats signed by a key that is neither the player's own nor trusted go to a device. */
  askUnknownKeys: boolean;
}

export const DEFAULT_SETTINGS: Settings = { folders: [], dumpFolders: [], targets: [], outputFolder: null, author: '', askUnknownKeys: true };

export type SettingsPatch = Partial<Pick<Settings, 'outputFolder' | 'author' | 'askUnknownKeys'>>;

/** A key with whether the keychain answers, so that it can sign; no secret is read to list it. */
export interface KeyRow extends KeyInfo {
  keychain: boolean;
}

/** A key brought in from a key file or a backup, with the name it had where that was cut for the list. */
export type Brought = KeyInfo & { was: string | null };

export interface TrustedKey {
  name: string;
  key_id: string;
  public: string;
}

export interface Trusted {
  keys: TrustedKey[];
  revoked: string[];
}

export interface KeychainState {
  ok: boolean;
  message: string | null;
}

export interface AppFolders {
  config: string;
  data: string;
}

/** A key to trust, as pasted text or as a file the player picked. */
export interface KeySource {
  text?: string;
  path?: string;
  name?: string;
}

export interface SettingsBackend {
  read(): Promise<Settings>;
  /** Changes these settings in one read and write on the Rust side; the folders change through the Library. */
  patch(change: SettingsPatch): Promise<Settings>;
  folders(): Promise<AppFolders>;
  keychain(): Promise<KeychainState>;
  keys(): Promise<KeyRow[]>;
  create(name: string): Promise<KeyInfo>;
  importKey(path: string): Promise<Brought>;
  publicText(keyId: string): Promise<string>;
  savePublic(keyId: string, path: string): Promise<void>;
  rotate(keyId: string, name: string): Promise<KeyInfo>;
  finish(keyId: string): Promise<KeyInfo>;
  revoke(keyId: string): Promise<KeyInfo>;
  backup(keyId: string, passphrase: string, path: string): Promise<void>;
  restore(path: string, passphrase: string): Promise<Brought>;
  trust(): Promise<Trusted>;
  trustPreview(src: KeySource): Promise<Trusted>;
  trustAdd(src: KeySource): Promise<TrustedKey[]>;
  trustRemove(keyId: string): Promise<void>;
  signature(path: string): Promise<string>;
}

async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

const src = (s: KeySource) => ({ text: s.text ?? null, path: s.path ?? null, name: s.name ?? null });

export const tauriSettings: SettingsBackend = {
  read: () => invoke('settings_read'),
  patch: (patch) => invoke('settings_patch', { patch }),
  folders: () => invoke('app_folders'),
  keychain: () => invoke('keychain_state'),
  keys: () => invoke('keys_list'),
  create: (name) => invoke('key_create', { name }),
  importKey: (path) => invoke('key_import', { path }),
  publicText: (keyId) => invoke('key_public', { keyId }),
  savePublic: (keyId, path) => invoke('key_save_public', { keyId, path }),
  rotate: (keyId, name) => invoke('key_rotate', { keyId, name }),
  finish: (keyId) => invoke('key_finish_handover', { keyId }),
  revoke: (keyId) => invoke('key_revoke', { keyId }),
  backup: (keyId, passphrase, path) => invoke('key_backup', { keyId, passphrase, path }),
  restore: (path, passphrase) => invoke('key_restore', { path, passphrase }),
  trust: () => invoke('trust_read'),
  trustPreview: (s) => invoke('trust_preview', src(s)),
  trustAdd: (s) => invoke('trust_add', src(s)),
  trustRemove: (keyId) => invoke('trust_remove', { keyId }),
  signature: (path) => invoke('signature_of', { path }),
};
