import { commands } from './commands.svelte';
import { inTauri } from './status.svelte';
import { toasts } from './toasts.svelte';
import { lastUpdate } from './updateState.svelte';

/** What `update_check` found (app/src-tauri/src/update.rs). */
export type UpdateState =
  | { state: 'off' }
  | { state: 'current' }
  | { state: 'available'; version: string; notes: string | null };

async function call<T>(cmd: string): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd);
}

export async function install(version: string): Promise<void> {
  toasts.show(`Getting Mistel ${version}; it starts again when it is in`, 'info');
  try {
    await call('update_install');
  } catch (e) {
    toasts.show(`The update did not install: ${e}`, 'bad');
  }
}

/** Looks for a newer Mistel. Quiet: only say something when there is one (the check at start). */
export async function checkForUpdates(quiet: boolean): Promise<void> {
  let found: UpdateState;
  lastUpdate.looking = true;
  try {
    found = await call<UpdateState>('update_check');
  } catch (e) {
    Object.assign(lastUpdate, { found: null, at: Date.now(), error: String(e), looking: false });
    if (!quiet) toasts.show(`Could not look for updates: ${e}`, 'bad');
    return;
  }
  Object.assign(lastUpdate, { found, at: Date.now(), error: null, looking: false });
  if (found.state === 'available') {
    const { version } = found;
    toasts.show(`Mistel ${version} is out`, 'info', { label: 'Update', run: () => void install(version) });
  } else if (!quiet) {
    toasts.show(found.state === 'off' ? 'Updates are off in this build' : 'Mistel is up to date', found.state === 'off' ? 'warn' : 'ok');
  }
}

/** The command in the palette, and one quiet look at start. */
export function registerUpdates(): void {
  commands.add({ id: 'app.updates', label: 'Check for updates', when: () => inTauri, run: () => void checkForUpdates(false) });
  if (inTauri) void checkForUpdates(true);
}
