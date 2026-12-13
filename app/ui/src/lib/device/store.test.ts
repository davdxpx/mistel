import { beforeEach, describe, expect, it, vi } from 'vitest';
import { status } from '$lib/status.svelte';
import { toasts } from '$lib/toasts.svelte';
import type { DeviceBackend } from './api';
import { DeviceStore } from './store.svelte';
import type { CheatRow, Discovery, LogLine, PairOutcome, Said, TestState } from './types';

// Made up: the device, the game, the cheats.
const discovery: Discovery = {
  adb: { path: '/sdk/adb', version: '35.0.2', managed: false, looked: [], error: null },
  devices: [{
    serial: 'THOR0000TEST01', reach: 'ready', state: 'device', link: 'usb', maker: 'AYN', model: 'AYN Thor', android: '13',
    peanuts: [{ package: 'dev.nxnative.android.test.peanuts', label: 'Peanuts Native test build', version: '0.1.11', debuggable: true, usable: true }],
    clockSkew: 0, problem: null,
  }],
  found: [],
};

const coins: CheatRow = {
  file: 0, id: 'coins', name: 'Coins never run out', group: null, run: 'on', master: false, touchesSave: false, value: '9999',
  fit: 'fits', reason: '', leftOut: null, key: 'Coins never run out', on: false,
};

function test(running: boolean, on = false): TestState {
  return {
    file: { label: 'lumen-drift.mncf', isPack: false, version: '5', gameId: '0100000000ABC000', gameName: 'Lumen Drift', games: [], files: 1 },
    statusKnown: true, appVersion: '0.1.11', game: { running, titleId: running ? '0100000000ABC000' : null, name: null, since: null, endedAs: null },
    library: null, build: { id: '1122334455667788', version: '1.0.2', from: 'pack' }, fits: 1, total: 1, cheats: [{ ...coins, on }], monitors: [],
    push: { sourceId: 'mistel-lumen-drift', sourceName: 'lumen-drift.mncf', there: false, enabled: true, builds: [], others: [] }, problem: null,
  };
}

const said = (over: Partial<Said> = {}): Said => ({ ok: true, error: null, message: null, missing: false, saveCopy: null, envLeft: null, ...over });

const pairOutcome = (over: Partial<PairOutcome> = {}): PairOutcome => ({
  paired: true,
  connected: true,
  address: 'thor.test:37155',
  message: 'Paired and connected to thor.test:37155',
  ...over,
});

function backend(over: Partial<DeviceBackend> = {}): DeviceBackend {
  return {
    discover: vi.fn(async () => discovery),
    connect: vi.fn(async () => 'connected to thor.test:40100'),
    pair: vi.fn(async () => pairOutcome()),
    installAdb: vi.fn(async (onProgress) => {
      onProgress({ stage: 'downloading', doneBytes: 100, totalBytes: 200 });
      return { path: '/data/platform-tools/adb', version: '35.0.2' };
    }),
    cancelInstallAdb: vi.fn(async () => true),
    removeAdb: vi.fn(async () => {}),
    restartAdb: vi.fn(async () => discovery),
    reconnectOffline: vi.fn(async () => discovery),
    disconnect: vi.fn(async () => discovery),
    enableWifi: vi.fn(async () => `198.51.100.42:${5555}`),
    state: vi.fn(async () => test(true)),
    push: vi.fn(async () => 2),
    hello: vi.fn(async () => said()),
    game: vi.fn(async () => said()),
    cheat: vi.fn(async () => said()),
    stats: vi.fn(async () => said()),
    logStart: vi.fn(async () => () => {}),
    ...over,
  };
}

async function ready(api: DeviceBackend): Promise<DeviceStore> {
  const s = new DeviceStore(api);
  s.source = { path: 'games/lumen-drift.mncf', inPack: null };
  await s.discover();
  await s.refresh();
  return s;
}

/** Node has no localStorage of its own in every version CI runs: a plain one in memory. */
function memoryStorage(): Storage {
  const m = new Map<string, string>();
  return {
    get length() { return m.size; },
    clear: () => m.clear(),
    getItem: (k) => m.get(k) ?? null,
    key: (i) => [...m.keys()][i] ?? null,
    removeItem: (k) => void m.delete(k),
    setItem: (k, v) => void m.set(k, String(v)),
  };
}

beforeEach(() => {
  vi.stubGlobal('localStorage', memoryStorage());
  status.device = null;
  toasts.list.splice(0);
});

describe('device store', () => {
  it('finds the device, names it in the status bar and reads the state', async () => {
    const api = backend();
    const s = await ready(api);
    expect(status.device).toBe('AYN Thor');
    expect(s.gate?.kind).toBe('ready');
    expect(s.targetKey).toBe('THOR0000TEST01|dev.nxnative.android.test.peanuts');
    expect(s.running).toBe(true);
    expect(api.state).toHaveBeenCalledWith(null, { serial: 'THOR0000TEST01', package: 'dev.nxnative.android.test.peanuts', clockSkew: 0 }, s.source, null);
  });

  it('a Peanuts build without the cheat command makes the switches say so', async () => {
    const api = backend({ cheat: vi.fn(async () => said({ ok: false, error: 'bad_args', missing: true })) });
    const s = await ready(api);
    await s.flip(s.test!.cheats[0], true);
    expect(s.control).toBe('missing');
    expect(s.pending.size).toBe(0);
    expect(toasts.list.at(-1)?.text).toContain('in-game panel');
  });

  it('a switch set from here shows until the device agrees', async () => {
    let on = false;
    const api = backend({ state: vi.fn(async () => test(true, on)) });
    const s = await ready(api);
    await s.flip(s.test!.cheats[0], true);
    expect(s.control).toBe('ready');
    expect(s.pending.get('Coins never run out')).toBe(true);
    await s.refresh();
    expect(s.pending.size).toBe(1);
    on = true;
    await s.refresh();
    expect(s.pending.size).toBe(0);
  });

  it('push tells how many versions went and reads again', async () => {
    const api = backend();
    const s = await ready(api);
    await s.push();
    expect(api.push).toHaveBeenCalledTimes(1);
    expect(api.state).toHaveBeenCalledTimes(2);
    expect(toasts.list.at(-1)?.text).toBe('Pushed: 2 versions of the game. Peanuts reads it at the next start of the game.');
    const failing = await ready(backend({ push: vi.fn(async () => { throw 'run-as: package not debuggable'; }) }));
    await failing.push();
    expect(toasts.list.at(-1)?.text).toBe('Not pushed: run-as: package not debuggable');
    expect(failing.busy).toBeNull();
  });

  it('start or stop follows the game', async () => {
    const api = backend({ state: vi.fn(async () => test(false)), game: vi.fn(async () => said({ saveCopy: '/x/saves-mistel/0100000000ABC000' })) });
    const s = await ready(api);
    await s.startStop();
    expect(api.game).toHaveBeenCalledWith(null, expect.anything(), '0100000000ABC000', true);
    expect(s.copyAt).not.toBeNull();
    expect(toasts.list.at(-1)?.text).toBe('The game starts on the device, on a copy of its save');
    const r = backend();
    const t = await ready(r);
    await t.startStop();
    expect(r.game).toHaveBeenCalledWith(null, expect.anything(), '0100000000ABC000', false);
  });

  it('a release build gives no target', async () => {
    const release = structuredClone(discovery);
    release.devices[0].peanuts[0].debuggable = false;
    release.devices[0].peanuts[0].usable = false;
    const s = new DeviceStore(backend({ discover: vi.fn(async () => release) }));
    s.source = { path: 'x.mncf', inPack: null };
    await s.discover();
    expect(s.gate?.kind).toBe('release-only');
    expect(s.target).toBeNull();
  });

  it('takes log lines: the frame rate, turn-offs, a new load clears them', () => {
    const s = new DeviceStore(backend());
    const l = (over: Partial<LogLine>): LogLine => ({ time: '14:02:11', text: '', kind: 'plain', cheat: null, off: false, fps: null, show: true, ...over });
    s.take(l({ fps: 59.8, show: false, kind: 'info' }));
    expect(s.fps).toBe(59.8);
    expect(s.log).toHaveLength(0);
    s.take(l({ cheat: 'Coins never run out', off: true, kind: 'warn', text: 'turning it off' }));
    expect(s.live.get('Coins never run out')?.off).toBe(true);
    s.take(l({ kind: 'info', text: 'cheats: /x.txt: build 1122334455667788: 2 cheats' }));
    expect(s.live.size).toBe(0);
    expect(s.log).toHaveLength(2);
  });

  it('remembers the chosen adb, device and build', () => {
    const s = new DeviceStore(backend());
    s.chooseAdb('/opt/adb');
    s.choose('THOR0000TEST01', 'dev.nxnative.android.test.peanuts');
    const again = new DeviceStore(backend());
    expect([again.adb, again.serial, again.pkg]).toEqual(['/opt/adb', 'THOR0000TEST01', 'dev.nxnative.android.test.peanuts']);
  });
});

describe('review: no stale state', () => {
  it('a slow answer for the file before is not shown for the file now', async () => {
    let release: (t: TestState) => void = () => {};
    const slow = new Promise<TestState>((r) => (release = r));
    let calls = 0;
    const api = backend({ state: vi.fn(() => (++calls === 1 ? slow : Promise.resolve({ ...test(false), file: { ...test(false).file, label: 'starfall.mncf', gameId: '0100000000DEF000' } }))) });
    const s = new DeviceStore(api);
    s.source = { path: 'games/lumen-drift.mncf', inPack: null };
    await s.discover();
    const first = s.refresh();
    s.source = { path: 'games/starfall.mncf', inPack: null };
    await s.refresh();
    release(test(true));
    await first;
    expect(s.test?.file.label).toBe('starfall.mncf');
  });

  it('start takes the game of the file now, on the device now', async () => {
    const api = backend({ state: vi.fn(async () => test(false)) });
    const s = new DeviceStore(api);
    s.source = { path: 'games/lumen-drift.mncf', inPack: null };
    await s.discover();
    await s.refresh();
    // another file is chosen, its state not read yet: nothing starts on the old game
    s.source = { path: 'games/starfall.mncf', inPack: null };
    await s.startStop();
    expect(api.game).not.toHaveBeenCalled();
  });
});

describe('review: push and log', () => {
  it('a newer copy on the device is not replaced unasked', async () => {
    const api = backend({ push: vi.fn(async (_a, _t, _s, _g, replace: boolean) => { if (!replace) throw 'newer: the device has a newer copy'; return 2; }) });
    const s = await ready(api);
    expect(await s.push()).toBe('newer');
    expect(await s.push(true)).toBe('done');
    expect(api.push).toHaveBeenLastCalledWith(null, expect.anything(), s.source, null, true);
  });

  it("says so when the device's log ends", async () => {
    let end: () => void = () => {};
    const api = backend({ logStart: vi.fn(async (_a, _s, _each, ended: () => void) => { end = ended; return () => {}; }) });
    const s = new DeviceStore(api);
    const stop = s.followLog('THOR0000TEST01');
    await Promise.resolve();
    end();
    expect(s.log.at(-1)?.text).toContain("log ended");
    stop();
  });
});

describe('adb install, pairing, and server actions', () => {
  it('keeps connect form open with hint when paired without auto-connect', async () => {
    const api = backend({
      pair: vi.fn(async () => pairOutcome({ connected: false, address: null, message: 'Paired. Enter the main Wireless debugging IP address and port to connect.' })),
    });
    const s = new DeviceStore(api);
    const outcome = await s.connect('thor.test:41231', '123 456');
    expect(outcome).toBe('paired');
    expect(s.connectOpen).toBe(true);
    expect(s.pairedHint).toContain('Wireless debugging');
    expect(toasts.list.at(-1)?.kind).toBe('info');

    const ok = await s.connect('thor.test:37155');
    expect(ok).toBe('connected');
    expect(s.pairedHint).toBeNull();
  });

  it('installs and removes managed adb with progress updates', async () => {
    const api = backend();
    const s = new DeviceStore(api);
    s.chooseAdb('/missing/adb');
    expect(await s.installAdb()).toBe(true);
    expect(s.adb).toBeNull();
    expect(s.installProgress).toBeNull();
    expect(s.busy).toBeNull();
    expect(toasts.list.at(-1)?.text).toBe('Installed adb 35.0.2');

    await s.removeAdb();
    expect(api.removeAdb).toHaveBeenCalledTimes(1);
    expect(s.busy).toBeNull();
  });

  it('restarts adb server, reconnects offline, disconnects, and enables wifi', async () => {
    const api = backend();
    const s = new DeviceStore(api);
    await s.restartAdb();
    await s.reconnectOffline();
    await s.disconnect('thor.test:37155');
    await s.enableWifi('THOR0000TEST01');
    expect(api.restartAdb).toHaveBeenCalledTimes(1);
    expect(api.reconnectOffline).toHaveBeenCalledTimes(1);
    expect(api.disconnect).toHaveBeenCalledWith(null, 'thor.test:37155');
    expect(api.enableWifi).toHaveBeenCalledWith(null, 'THOR0000TEST01');
    expect(s.busy).toBeNull();
  });
});
