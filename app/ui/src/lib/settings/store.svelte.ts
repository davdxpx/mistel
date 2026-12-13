import { library } from '../library/store.svelte';
import type { CoreError, KeyInfo } from '../library/types';
import { inTauri, status } from '../status.svelte';
import { toasts } from '../toasts.svelte';
import { workspace } from '../workspace.svelte';
import { DEFAULT_SETTINGS, tauriSettings, type AppFolders, type Brought, type KeychainState, type KeyRow, type KeySource, type Settings, type SettingsBackend, type SettingsPatch, type Trusted, type TrustedKey } from './api';
import { signable, type SectionId } from './model';

type Folders = Pick<Settings, 'folders' | 'dumpFolders' | 'targets'>;

/** Where the folders live: the Library's store, so that a change scans again. */
export interface FolderLib {
  config: Folders;
  loadConfig(): Promise<void>;
  setConfig(c: Folders): Promise<void>;
}

const message = (e: unknown): string => {
  const m = (e as CoreError)?.message ?? String(e);
  // a sentence starts with a capital; a message that starts with a file name keeps it as it is
  return /^[a-z]+ /.test(m) ? m.charAt(0).toUpperCase() + m.slice(1) : m;
};

/** Words for a key whose name was cut to fit the list. */
const cut = (k: Brought): string => (k.was ? ` (its name was longer or on several lines, and is cut to fit)` : '');

/** The Settings screen's state: the settings file, the keys and the authors the player trusts. */
export class SettingsStore {
  section = $state<SectionId>('keys');
  settings = $state<Settings>({ ...DEFAULT_SETTINGS });
  keys = $state<KeyRow[]>([]);
  keychain = $state<KeychainState | null>(null);
  trusted = $state<Trusted>({ keys: [], revoked: [] });
  folders = $state<AppFolders | null>(null);
  error = $state<string | null>(null);
  /** A key step going on, so that its buttons wait. */
  busy = $state<string | null>(null);
  #loading: Promise<void> | null = null;

  constructor(
    private api: SettingsBackend = tauriSettings,
    private lib: FolderLib = library,
  ) {}

  /** Reads everything once per window; later calls read the keys and the trust list again. */
  load(): Promise<void> {
    if (!inTauri && this.api === tauriSettings) {
      this.error = 'Settings are kept on this computer; open them in the Mistel window.';
      return Promise.resolve();
    }
    if (this.#loading) return this.#loading.then(() => this.refresh());
    this.#loading = (async () => {
      try {
        this.settings = await this.api.read();
        this.error = null;
      } catch (e) {
        this.error = message(e);
      }
      this.folders = await this.api.folders().catch(() => null);
      await this.refresh();
    })();
    return this.#loading;
  }

  /** The keychain, the keys and the trust list, read again. */
  async refresh(): Promise<void> {
    this.keychain = await this.api.keychain().catch((e) => ({ ok: false, message: message(e) }));
    await this.#keys();
    this.trusted = await this.api.trust().catch((e) => {
      this.error = message(e);
      return this.trusted;
    });
  }

  async #keys(): Promise<void> {
    try {
      this.keys = await this.api.keys();
    } catch (e) {
      this.error = message(e);
      return;
    }
    // the Library and Packs tell your own files by these keys
    library.keys = this.keys;
    const current = status.signingKeyId
      ? this.keys.find((k) => k.key_id === status.signingKeyId && signable(k))
      : undefined;
    const key = current ?? [...this.keys].reverse().find((k) => k.state === 'active');
    status.signingKey = key?.name ?? null;
    status.signingKeyId = key?.key_id ?? null;
  }

  /** Selects the active signing key (or null for unsigned local tests) in status bar and callers. */
  chooseSigningKey(keyId: string | null): void {
    if (!keyId) {
      status.signingKey = null;
      status.signingKeyId = null;
      return;
    }
    const row = this.keys.find((k) => k.key_id === keyId);
    status.signingKey = row?.name ?? keyId;
    status.signingKeyId = row?.key_id ?? keyId;
  }

  /** Changes some settings; the Rust side reads, changes and writes in one step, so folders written meanwhile stay. */
  async patch(change: SettingsPatch): Promise<boolean> {
    try {
      this.settings = await this.api.patch(change);
      return true;
    } catch (e) {
      toasts.show(`Not saved: ${message(e)}`, 'bad');
      return false;
    }
  }

  #folders: Promise<void> = Promise.resolve();

  /**
   * Changes the Library's folders, through the Library so that it scans again. Changes go one after another, and each
   * is worked out from the lists the one before wrote, so that two quick removals both stay removed.
   */
  setFolders(change: (now: Folders) => Partial<Folders>): Promise<void> {
    const run = async () => {
      try {
        // the lists as they are now, never an empty start that would write over them
        await this.lib.loadConfig();
      } catch (e) {
        toasts.show(`Not saved: ${message(e)}`, 'bad');
        return;
      }
      const now = $state.snapshot(this.lib.config) as Folders;
      const c = { ...now, ...change(now) };
      await this.lib.setConfig(c);
      this.settings = { ...this.settings, ...c };
    };
    this.#folders = this.#folders.then(run, run);
    return this.#folders;
  }

  /** Runs one key step: says what it did, or why not, and reads the keys again. */
  async #step<T>(what: string, run: () => Promise<T>, done: (r: T) => string): Promise<T | null> {
    if (this.busy) return null;
    this.busy = what;
    try {
      const r = await run();
      toasts.show(done(r), 'ok');
      return r;
    } catch (e) {
      toasts.show(message(e), 'bad');
      return null;
    } finally {
      this.busy = null;
      await this.#keys();
    }
  }

  create(name: string): Promise<KeyInfo | null> {
    return this.#step('create', () => this.api.create(name), (k) => `${k.name} is in the keychain`);
  }

  importKey(path: string): Promise<KeyInfo | null> {
    return this.#step('import', () => this.api.importKey(path), (k) => `${k.name} is in the keychain${cut(k)}. The key file is still where it was: keep it offline, or delete it yourself`);
  }

  rotate(keyId: string, name: string): Promise<KeyInfo | null> {
    return this.#step('rotate', () => this.api.rotate(keyId, name), (k) => `${k.name} is made. Releases are signed with both keys until you finish the hand-over`);
  }

  finish(keyId: string): Promise<KeyInfo | null> {
    return this.#step('finish', () => this.api.finish(keyId), (k) => `${k.name} is retired: it signs nothing from now on`);
  }

  revoke(keyId: string): Promise<KeyInfo | null> {
    return this.#step('revoke', () => this.api.revoke(keyId), (k) => `${k.name} is revoked. Tell players its key id, ${k.key_id}, so that their runtimes learn it`);
  }

  backup(keyId: string, passphrase: string, path: string): Promise<boolean> {
    return this.#step('backup', () => this.api.backup(keyId, passphrase, path).then(() => true), () => 'Saved an encrypted backup').then((r) => r === true);
  }

  restore(path: string, passphrase: string): Promise<KeyInfo | null> {
    return this.#step('restore', () => this.api.restore(path, passphrase), (k) => `${k.name} is back in the keychain${cut(k)}`);
  }

  savePublic(keyId: string, path: string): Promise<boolean> {
    return this.#step('public', () => this.api.savePublic(keyId, path).then(() => true), () => 'Saved the public key').then((r) => r === true);
  }

  /** The public key file's text of a key, for the clipboard. */
  publicText(keyId: string): Promise<string> {
    return this.api.publicText(keyId);
  }

  /** What a pasted text or a picked file gives, before it is added; an error in words where it gives nothing. */
  #previewSeq = 0;

  async previewTrust(src: KeySource): Promise<Trusted | string | undefined> {
    const seq = ++this.#previewSeq;
    const r = await this.api.trustPreview(src).catch((e) => message(e));
    // an answer for text the box no longer holds is dropped
    return seq === this.#previewSeq ? r : undefined;
  }

  async addTrust(src: KeySource): Promise<TrustedKey[] | null> {
    try {
      const added = await this.api.trustAdd(src);
      this.trusted = await this.api.trust();
      toasts.show(added.length ? `Trusted: ${added.map((k) => k.name).join(', ')}` : 'Those keys are on the list already', added.length ? 'ok' : 'info');
      return added;
    } catch (e) {
      toasts.show(message(e), 'bad');
      return null;
    }
  }

  async removeTrust(keyId: string): Promise<void> {
    try {
      await this.api.trustRemove(keyId);
      this.trusted = await this.api.trust();
    } catch (e) {
      toasts.show(message(e), 'bad');
    }
  }

  /**
   * Whether cheats may go to a device without a question: always, unless the player asked to be asked and the file
   * or pack is signed by a key that is neither theirs nor trusted. `ask` puts the question.
   */
  async mayPush(path: string, ask: (text: string) => Promise<boolean>): Promise<boolean> {
    await this.load();
    if (!this.settings.askUnknownKeys) return true;
    const sig = await this.api.signature(path).catch(() => null);
    if (sig === 'verified' || sig === 'unsigned') return true;
    const name = path.split(/[\\/]/).pop() ?? path;
    const why =
      sig === 'unknown-key' ? 'is signed by a key that is neither yours nor one you trust'
      : sig === 'revoked' ? 'is signed by a key that is revoked'
      : sig === 'invalid' ? 'was changed after it was signed'
      : 'could not be checked';
    return ask(`${name} ${why}. Send its cheats to the device anyway?`);
  }
}

export const settingsStore = new SettingsStore();

/** Opens Settings at a section. */
export function openSettings(section: SectionId): void {
  settingsStore.section = section;
  workspace.go('settings');
}
