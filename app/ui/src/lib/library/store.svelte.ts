import { inTauri, status } from '../status.svelte';
import { toasts } from '../toasts.svelte';
import { rows } from './model';
import type { Config, Copied, CopyItem, CopyState, CoreError, Index, KeyInfo, PackDetails } from './types';

/** The library both screens share: the folders, the last scan, the player's keys, and the runs going on. */

export type Run = 'scan' | 'copy';

// The Tauri API loads on demand, as everywhere in the app, so the interface also runs in a plain browser.
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

export function message(e: unknown): string {
  return (e as CoreError)?.message ?? String(e);
}

class LibraryStore {
  config = $state<Config>({ folders: [], dumpFolders: [], targets: [] });
  index = $state<Index | null>(null);
  keys = $state<KeyInfo[]>([]);
  error = $state<string | null>(null);
  /** Runs going on, with how far they are. */
  progress = $state<Partial<Record<Run, { done: number; total: number }>>>({});
  #started = false;
  #config: Promise<void> | null = null;

  /** Reads the folders once per window, without a scan. */
  loadConfig(): Promise<void> {
    if (!inTauri) return Promise.resolve();
    return (this.#config ??= invoke<Config>('library_config').then(
      (c) => {
        this.config = c;
      },
      (e) => {
        this.#config = null;
        throw e;
      },
    ));
  }

  /** Reads the folders and scans once per window; later calls only scan again. */
  async start(): Promise<void> {
    if (this.#started) return this.scan();
    this.#started = true;
    if (!inTauri) {
      this.error = 'The library scans folders on this PC; open it in the Mistel window.';
      return;
    }
    const { listen } = await import('@tauri-apps/api/event');
    await listen<{ run: Run; done: number; total: number }>('run-progress', (e) => {
      if (this.progress[e.payload.run]) this.progress[e.payload.run] = { done: e.payload.done, total: e.payload.total };
    });
    try {
      await this.loadConfig();
      this.keys = await invoke<KeyInfo[]>('own_keys').catch(() => []);
    } catch (e) {
      this.error = message(e);
      return;
    }
    await this.scan();
  }

  async setConfig(config: Config): Promise<void> {
    try {
      await invoke('set_library_config', { config });
      this.config = config;
    } catch (e) {
      toasts.show(message(e), 'bad');
      return;
    }
    await this.scan();
  }

  /** Scans again; only files that changed are read again. */
  async scan(): Promise<void> {
    if (!inTauri || this.progress.scan) return;
    this.progress.scan = { done: 0, total: 0 };
    try {
      this.index = await invoke<Index>('library_scan');
      this.error = null;
      this.#status();
    } catch (e) {
      if ((e as CoreError)?.kind !== 'cancelled') this.error = message(e);
    } finally {
      delete this.progress.scan;
    }
  }

  cancel(run: Run): Promise<boolean> {
    return invoke<boolean>('cancel_run', { run });
  }

  packDetails(path: string): Promise<PackDetails> {
    return invoke<PackDetails>('pack_read', { path });
  }

  states(items: CopyItem[]): Promise<CopyState[]> {
    return items.length ? invoke<CopyState[]>('copy_states', { items }) : Promise.resolve([]);
  }

  /** Copies with progress; returns false when it failed or was stopped. */
  async copy(items: CopyItem[], done: string): Promise<boolean> {
    if (this.progress.copy || !items.length) return false;
    this.progress.copy = { done: 0, total: items.length };
    try {
      const r = await invoke<Copied>('copy_files', { items });
      const kept = r.kept.length ? `; ${r.kept.length} newer cop${r.kept.length === 1 ? 'y' : 'ies'} left as ${r.kept.length === 1 ? 'it was' : 'they were'}` : '';
      toasts.show(done + kept, 'ok');
      return true;
    } catch (e) {
      toasts.show((e as CoreError)?.kind === 'cancelled' ? 'Copy stopped' : message(e), (e as CoreError)?.kind === 'cancelled' ? 'info' : 'bad');
      return false;
    } finally {
      delete this.progress.copy;
    }
  }

  #status(): void {
    if (!this.index) return;
    const rs = rows(this.index, this.keys);
    status.badges.library = rs.filter((r) => r.state === 'new').length || undefined;
    const d = this.index.dumps;
    const mods = d.reduce((n, x) => n + x.modules.length, 0);
    status.dumps = d.length ? `${this.config.dumpFolders[0] ?? d[0].path}, ${mods} module${mods === 1 ? '' : 's'}` : null;
    const key = this.keys.find((k) => k.state === 'active');
    if (key) status.signingKey = key.name;
  }
}

export const library = new LibraryStore();
