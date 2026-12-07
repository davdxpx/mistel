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
