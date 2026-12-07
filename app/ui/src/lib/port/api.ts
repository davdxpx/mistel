import type { Backend, PortProgress } from './types';

// The Tauri API loads on demand, as everywhere in the app, so the interface also runs in a plain browser.
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

/** The port commands of the Mistel window (app/src-tauri/src/port.rs). */
export const tauriBackend: Backend = {
  file: (source) => invoke('port_file', { source }),
  main: (path) => invoke('port_main', { path }),
  run: (request) => invoke('port_run', { request }),
  stop: (run) => invoke('port_stop', { run }),
  forget: (run) => invoke('port_forget', { run }),
  target: (run) => invoke('port_target', { run }),
  write: (request) => invoke('port_write', { request }),
  listen: async (hear) => {
    const { listen } = await import('@tauri-apps/api/event');
    return listen<PortProgress>('port-progress', (e) => hear(e.payload));
  },
};
