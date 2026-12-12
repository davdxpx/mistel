import type { Discovery, InstallProgress, InstallResult, LogLine, PairOutcome, Said, SourceRef, Target, TestState } from './types';

/** The Rust commands of the Test screen. adb itself is only ever called on the Rust side. */
export interface DeviceBackend {
  discover(adb: string | null): Promise<Discovery>;
  connect(adb: string | null, address: string): Promise<string>;
  pair(adb: string | null, address: string, code: string): Promise<PairOutcome>;
  installAdb(onProgress: (p: InstallProgress) => void): Promise<InstallResult>;
  cancelInstallAdb(): Promise<boolean>;
  removeAdb(): Promise<void>;
  restartAdb(adb: string | null): Promise<Discovery>;
  reconnectOffline(adb: string | null): Promise<Discovery>;
  disconnect(adb: string | null, address: string): Promise<Discovery>;
  enableWifi(adb: string | null, serial: string): Promise<string>;
  state(adb: string | null, target: Target, source: SourceRef, game: string | null): Promise<TestState>;
  push(adb: string | null, target: Target, source: SourceRef, game: string | null, replaceNewer: boolean): Promise<number>;
  hello(adb: string | null, target: Target): Promise<Said>;
  game(adb: string | null, target: Target, title: string, start: boolean): Promise<Said>;
  cheat(adb: string | null, target: Target, title: string, key: string, on: boolean): Promise<Said>;
  stats(adb: string | null, target: Target): Promise<Said>;
  logStart(adb: string | null, serial: string, each: (l: LogLine) => void, ended: () => void): Promise<() => void>;
}

async function call<T>(cmd: string, args: Record<string, unknown>): Promise<T> {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<T>(cmd, args);
}

let streams = 0;

export const tauriDevice: DeviceBackend = {
  discover: (adb) => call('device_discover', { adb }),
  connect: (adb, address) => call('device_connect', { adb, address }),
  pair: (adb, address, code) => call('device_pair', { adb, address, code }),
  async installAdb(onProgress) {
    const { listen } = await import('@tauri-apps/api/event');
    const unlisten = await listen<InstallProgress>('adb-install-progress', (e) => onProgress(e.payload));
    try {
      return await call('device_adb_install', {});
    } finally {
      unlisten();
    }
  },
  cancelInstallAdb: () => call('device_adb_install_cancel', {}),
  removeAdb: () => call('device_adb_remove', {}),
  restartAdb: (adb) => call('device_adb_restart', { adb }),
  reconnectOffline: (adb) => call('device_adb_reconnect', { adb }),
  disconnect: (adb, address) => call('device_disconnect', { adb, address }),
  enableWifi: (adb, serial) => call('device_enable_wifi', { adb, serial }),
  state: (adb, target, source, game) => call('device_state', { adb, request: { target, source, game } }),
  push: (adb, target, source, game, replaceNewer) => call('device_push', { adb, request: { target, source, game }, replaceNewer }),
  hello: (adb, target) => call('device_hello', { adb, target }),
  game: (adb, target, title, start) => call('device_game', { adb, target, title, start }),
  cheat: (adb, target, title, key, on) => call('device_cheat', { adb, target, title, key, on }),
  stats: (adb, target) => call('device_stats', { adb, target }),
  async logStart(adb, serial, each, ended) {
    const { listen } = await import('@tauri-apps/api/event');
    // this stream's own mark: the end of a stream before it (a device switch) is not this one's
    const tag = ++streams;
    const unlisten = await listen<LogLine>('device-log', (e) => each(e.payload));
    const unlistenEnd = await listen<number>('device-log-ended', (e) => {
      if (e.payload === tag) ended();
    });
    try {
      await call('device_log_start', { adb, serial, tag });
    } catch (e) {
      unlisten();
      unlistenEnd();
      throw e;
    }
    return () => {
      unlisten();
      unlistenEnd();
      void call('device_log_stop', {});
    };
  },
};
