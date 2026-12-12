import { beforeEach, describe, expect, it, vi } from 'vitest';

type Handler = (e: { payload: unknown }) => void;
const handlers = new Map<string, Handler[]>();
const invoked: { cmd: string; args: Record<string, unknown> }[] = [];

vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, cb: Handler) => {
    handlers.set(name, [...(handlers.get(name) ?? []), cb]);
    return () => handlers.set(name, (handlers.get(name) ?? []).filter((h) => h !== cb));
  },
}));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (cmd: string, args: Record<string, unknown>) => {
    invoked.push({ cmd, args });
    if (cmd === 'device_adb_install') {
      emit('adb-install-progress', { stage: 'downloading', doneBytes: 1024, totalBytes: 2048 });
      return { path: '/data/platform-tools/adb', version: '35.0.2' };
    }
    return undefined;
  },
}));

const { tauriDevice } = await import('./api');
const emit = (name: string, payload: unknown) => (handlers.get(name) ?? []).forEach((h) => h({ payload }));

beforeEach(() => {
  handlers.clear();
  invoked.length = 0;
});

describe('review: the log of another stream', () => {
  it("does not end this stream's log", async () => {
    const first = vi.fn();
    const stop = await tauriDevice.logStart(null, 'SERIAL-A', () => {}, first);
    const firstTag = invoked.find((c) => c.cmd === 'device_log_start')?.args.tag;
    stop();
    const second = vi.fn();
    await tauriDevice.logStart(null, 'SERIAL-B', () => {}, second);
    const secondTag = invoked.filter((c) => c.cmd === 'device_log_start')[1]?.args.tag;
    expect(secondTag).not.toBe(firstTag);
    // the stream before the switch ends late: the new one's log goes on
    emit('device-log-ended', firstTag);
    expect(second).not.toHaveBeenCalled();
    expect(first).not.toHaveBeenCalled();
    // its own end is said
    emit('device-log-ended', secondTag);
    expect(second).toHaveBeenCalledTimes(1);
  });
});

describe('adb management commands', () => {
  it('forwards progress events during install and unlistens afterwards', async () => {
    const progress = vi.fn();
    const res = await tauriDevice.installAdb(progress);
    expect(res).toEqual({ path: '/data/platform-tools/adb', version: '35.0.2' });
    expect(progress).toHaveBeenCalledWith({ stage: 'downloading', doneBytes: 1024, totalBytes: 2048 });
    expect(handlers.get('adb-install-progress')).toEqual([]);
  });

  it('calls the expected tauri commands for server and wifi management', async () => {
    await tauriDevice.cancelInstallAdb();
    await tauriDevice.removeAdb();
    await tauriDevice.restartAdb('/opt/adb');
    await tauriDevice.reconnectOffline(null);
    await tauriDevice.disconnect(null, 'thor.test:37155');
    await tauriDevice.enableWifi(null, 'THOR0000TEST01');
    expect(invoked.map((c) => c.cmd)).toEqual([
      'device_adb_install_cancel',
      'device_adb_remove',
      'device_adb_restart',
      'device_adb_reconnect',
      'device_disconnect',
      'device_enable_wifi',
    ]);
  });
});
