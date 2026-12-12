import { describe, expect, it } from 'vitest';
import { aboutCheat, adbSourceLabel, applyLog, deviceLine, formatBytes, gameHead, gate, installProgressLine, isLoadLine, keep, pushLine, rowView, saveNote, startBlock, type Live, type RowContext } from './model';
import type { CheatRow, Device, Discovery, LogLine, TestState } from './types';

// Made up: serials, models, versions, games, cheats.
function device(over: Partial<Device> = {}): Device {
  return {
    serial: 'THOR0000TEST01', reach: 'ready', state: 'device', link: 'usb', maker: 'AYN', model: 'AYN Thor', android: '13',
    peanuts: [{ package: 'dev.nxnative.android.test.peanuts', label: 'Peanuts Native test build', version: '0.1.11', debuggable: true, usable: true }],
    clockSkew: 0, problem: null, ...over,
  };
}

function disc(devices: Device[], over: Partial<Discovery['adb']> = {}): Discovery {
  return { adb: { path: '/sdk/adb', version: '35.0.2', managed: false, looked: [], error: null, ...over }, devices, found: [] };
}

describe('gate', () => {
  it('says what is missing, one step at a time', () => {
    expect(gate(null, null, null, true)).toBeNull();
    expect(gate(disc([], { path: null, looked: ['/a/adb'] }), null, null, true)).toEqual({ kind: 'no-adb', looked: ['/a/adb'] });
    expect(gate(disc([], { error: 'cannot bind' }), null, null, true)?.kind).toBe('adb-error');
    expect(gate(disc([]), null, null, true)?.kind).toBe('no-device');
    expect(gate(disc([device({ reach: 'unauthorized', peanuts: [] })]), null, null, true)?.kind).toBe('unauthorized');
    expect(gate(disc([device({ reach: 'offline' })]), null, null, true)?.kind).toBe('offline');
    expect(gate(disc([device({ reach: 'no-permissions' })]), null, null, true)?.kind).toBe('no-permissions');
    expect(gate(disc([device({ problem: 'timeout' })]), null, null, true)?.kind).toBe('not-answering');
    expect(gate(disc([device({ peanuts: [] })]), null, null, true)?.kind).toBe('no-peanuts');
    expect(gate(disc([device()]), null, null, false)?.kind).toBe('no-source');
    expect(gate(disc([device()]), null, null, true)?.kind).toBe('ready');
  });

  it('never offers a release build for files', () => {
    const release = device({ peanuts: [{ package: 'dev.nxnative.android.peanuts', label: 'Peanuts Native', version: '0.1.11', debuggable: false, usable: false }] });
    const g = gate(disc([release]), null, null, true);
    expect(g?.kind).toBe('release-only');
  });

  it('keeps the chosen device while it is listed, else takes a ready one', () => {
    const a = device({ serial: 'A', reach: 'offline' });
    const b = device({ serial: 'B' });
    const g = gate(disc([a, b]), null, null, true);
    expect(g && 'device' in g ? g.device.serial : null).toBe('B');
    const chosen = gate(disc([a, b]), 'A', null, true);
    expect(chosen?.kind).toBe('offline');
  });
});

describe('header', () => {
  it('names device, Android and build as the board does', () => {
    const d = device();
    expect(deviceLine(d, d.peanuts[0])).toBe('AYN Thor, Android 13, Peanuts Native test build');
    expect(deviceLine(device({ link: 'network', model: null, android: null }), null)).toBe('THOR0000TEST01, over the network');
  });
});

function row(over: Partial<CheatRow> = {}): CheatRow {
  return {
    file: 0, id: 'coins', name: 'Coins never run out', group: null, run: 'on', master: false, touchesSave: false, value: '9999',
    fit: 'fits', reason: '', leftOut: null, key: 'Coins never run out', on: true, ...over,
  };
}

function ctx(over: Partial<RowContext> = {}): RowContext {
  return { running: true, control: 'unknown', live: new Map(), buildKnown: true, readable: true, ...over };
}

describe('rows', () => {
  it('a cheat that is on in the running game can be switched', () => {
    const v = rowView(row(), ctx());
    expect(v).toMatchObject({ on: true, disabled: false, tone: 'ok', value: '9999', line: 'On.' });
  });

  it('stays off with the reason where it does not fit', () => {
    const v = rowView(row({ fit: 'stays-off', reason: 'expect-mismatch', on: true }), ctx());
    expect(v.on).toBe(false);
    expect(v.disabled).toBe(true);
    expect(v.value).toBe('off');
    expect(v.line).toBe('Stays off: expect-mismatch, the code there changed');
    expect(rowView(row({ leftOut: 'atmosphere:too-many' }), ctx()).line).toContain('127 cheats');
  });

  it('shows what the game turned off, from the log', () => {
    const live = new Map<string, Live>([['Coins never run out', { text: 'cheat "Coins never run out": ..., turning it off', off: true }]]);
    const v = rowView(row(), ctx({ live }));
    expect(v.on).toBe(false);
    expect(v.tone).toBe('bad');
    expect(v.line.startsWith('Turned off by the game')).toBe(true);
  });

  it('says honestly when the switch cannot reach the game', () => {
    expect(rowView(row(), ctx({ control: 'missing' })).why).toContain('in-game panel');
    expect(rowView(row(), ctx({ running: false })).why).toBe('Start the game to switch cheats');
    expect(rowView(row(), ctx({ running: false })).line).toBe('On at the last start.');
    expect(rowView(row({ key: null }), ctx()).line).toContain('next start');
    expect(rowView(row({ key: null }), ctx({ running: false })).line).toContain('push, then start');
    expect(rowView(row({ master: true, value: null }), ctx())).toMatchObject({ disabled: true, value: 'on', tone: 'ok' });
    expect(rowView(row({ on: null }), ctx()).line).toBe('Nothing tells yet whether it is on');
    expect(rowView(row(), ctx({ buildKnown: false })).line).toContain('start the game once');
    expect(rowView(row(), ctx({ buildKnown: false, readable: false })).line).toContain('cannot be read');
  });

  it('marks a run-once cheat that touches the save', () => {
    const v = rowView(row({ run: 'once', touchesSave: true, value: null, on: false }), ctx());
    expect(v.value).toBe('once');
    expect(v.line).toBe('Off. Runs once when switched on. Touches the save.');
  });
});

function state(over: Partial<TestState> = {}): TestState {
  return {
    file: { label: 'lumen-drift.mncf', isPack: false, version: '5', gameId: '0100000000ABC000', gameName: 'Lumen Drift', games: [], files: 1 },
    statusKnown: true, appVersion: '0.1.11', game: { running: true, titleId: '0100000000ABC000', name: 'Lumen Drift', since: null, endedAs: null },
    library: null, build: { id: '1122334455667788', version: '1.0.2', from: 'pack' }, fits: 58, total: 60, cheats: [], monitors: [],
    push: { sourceId: 'mistel-lumen-drift', sourceName: 'lumen-drift.mncf', there: true, enabled: true, builds: [{ build: '1122334455667788', copy: 'same', written: 1765000000 }], others: [] },
    problem: null, ...over,
  };
}

describe('game head', () => {
  it('reads as the board', () => {
    expect(gameHead(state(), 59.8)).toEqual({ title: 'Lumen Drift 1.0.2', meta: 'lumen-drift.mncf v5, 58 of 60 cheats fit, 59.8 fps' });
    expect(gameHead(state({ build: null }), null).meta).toBe('lumen-drift.mncf v5, the version on the device is not known yet');
    const stopped = state({ game: { running: false, titleId: null, name: null, since: null, endedAs: null } });
    expect(gameHead(stopped, 59.8).meta).not.toContain('fps');
  });
});

describe('push line', () => {
  it('compares the device copy with the file', () => {
    expect(pushLine(state()).tone).toBe('ok');
    expect(pushLine(state()).text).toMatch(/^On the device, the same as yours \(pushed \d\d:\d\d\)$/);
    const older = state();
    older.push.builds[0].copy = 'older';
    expect(pushLine(older)).toMatchObject({ tone: 'warn' });
    expect(pushLine(older).text).toContain('your file changed since');
    const newer = state();
    newer.push.builds[0].copy = 'newer';
    expect(pushLine(newer).text).toContain('newer copy');
    expect(pushLine(state({ push: { ...state().push, there: false } })).text).toBe('Not on the device yet');
    expect(pushLine(state({ push: { ...state().push, enabled: false } })).text).toContain('switched off in Peanuts');
    const other = state({ build: { id: 'FFFFFFFFFFFFFFFF', version: '2.0.0', from: 'pack' } });
    expect(pushLine(other).text).toBe('On the device, but without a file for 2.0.0');
  });
});

function line(over: Partial<LogLine>): LogLine {
  return { time: '14:02:11', text: '', kind: 'plain', cheat: null, off: false, fps: null, show: true, ...over };
}

describe('log', () => {
  it('keeps a turn-off until the file loads again', () => {
    const live = new Map<string, Live>();
    applyLog(live, line({ cheat: 'Run speed', text: 'turning it off', off: true, kind: 'warn' }));
    applyLog(live, line({ cheat: 'Run speed', text: 'write 4 bytes', kind: 'ok' }));
    expect(live.get('Run speed')?.off).toBe(true);
    applyLog(live, line({ text: 'no cheat at all' }));
    expect(live.size).toBe(1);
    expect(isLoadLine(line({ kind: 'info', text: 'cheats: /x.txt: build 1122334455667788: 6 cheats' }))).toBe(true);
    expect(isLoadLine(line({ kind: 'info', text: 'play m3 ok' }))).toBe(false);
  });

  it('keeps the newest lines only', () => {
    let l: LogLine[] = [];
    for (let i = 0; i < 5; i++) l = keep(l, line({ text: String(i) }), 3);
    expect(l.map((x) => x.text)).toEqual(['2', '3', '4']);
  });
});

describe('save note', () => {
  it('names the copy the test build plays on, and the risk elsewhere', () => {
    const test = 'dev.nxnative.android.test.peanuts';
    expect(saveNote(test, null, 1)).toBe('One cheat touches the save. Each start from here plays on a fresh copy of the save; the save in Peanuts stays as it was.');
    expect(saveNote(test, new Date(2026, 0, 1, 14, 2).getTime(), 1)).toBe('Taken at 14:02, before the game started: it plays on the copy, the save in Peanuts stays as it was.');
    expect(saveNote('dev.nxnative.android.peanutsdev', null, 2)).toBe('2 cheats touch the save. Each start from here plays on a fresh copy of the save; the save in Peanuts stays as it was.');
    expect(saveNote('dev.nxnative.android.manual.peanuts', null, 2)).toBe("2 cheats touch the save. This build plays on the game's own save, and Peanuts takes no backup: copy the save first.");
    expect(saveNote(test, null, 0).startsWith('No cheat of this file touches the save.')).toBe(true);
    expect(saveNote(null, null, null)).toBe('Shows here once a device with a Peanuts Native build is connected.');
    // nothing chosen yet: no sentence about a file
    expect(saveNote(test, null, null)).toBe('Each start from here plays on a fresh copy of the save; the save in Peanuts stays as it was.');
  });
});

describe('start', () => {
  it('says why Peanuts would refuse a start', () => {
    const stopped = { running: false, titleId: null, name: null, since: null, endedAs: null };
    const ready = { titleId: '0100000000ABC000', name: 'Lumen Drift', state: 'ready', pack: '/x' };
    expect(startBlock(state({ game: stopped, library: ready }))).toBeNull();
    expect(startBlock(state({ game: stopped, library: { ...ready, state: 'build' } }))).toBe('Lumen Drift is not built in Peanuts yet: build it there, then start it here.');
    expect(startBlock(state({ game: stopped, library: null }))).toContain('does not list Lumen Drift');
    expect(startBlock(state({ game: { ...stopped, running: true, titleId: '0100000000DEF000', name: 'Other Game' } }))).toContain('Another game runs on the device (Other Game)');
    // running here, or nothing known yet: the button stays
    expect(startBlock(state())).toBeNull();
    expect(startBlock(state({ statusKnown: false, game: stopped, library: null }))).toBeNull();
  });
});

describe('row words', () => {
  it('leaves out the cheat name the row shows already', () => {
    expect(aboutCheat('cheat "Coins never run out": write 4 bytes of 0x270f at guest address 0x80001a2b30 (main+0x1A2B30)')).toBe(
      'write 4 bytes of 0x270f at guest address 0x80001a2b30 (main+0x1A2B30)',
    );
    expect(aboutCheat('[RED] cheat "Moon jump on L": code at main+0x9C3A0 is not what it was made for, turning it off')).toBe(
      'code at main+0x9C3A0 is not what it was made for, turning it off',
    );
    expect(aboutCheat('cheats: "Run speed" stopped running: 1 code word goes back to the game\'s own')).toBe(
      "stopped running: 1 code word goes back to the game's own",
    );
    expect(aboutCheat('cheats: main\'s code is written with the game\'s threads stopped')).toBe("cheats: main's code is written with the game's threads stopped");
  });

  it('names what Peanuts\' file cannot hold, and when the game turned a cheat off', () => {
    expect(rowView(row({ leftOut: 'atmosphere:run', run: 'once' }), ctx()).line).toBe("Stays off: Peanuts' file has no cheats that run once or for a time");
    const live = new Map<string, Live>([['Coins never run out', { text: 'turning it off', off: true }]]);
    expect(rowView(row(), ctx({ live, running: false })).line).toBe('Turned off by the game in the last run: turning it off');
  });
});

describe('adb helpers', () => {
  it('describes adb source and formats install progress', () => {
    expect(adbSourceLabel(null, { path: '/d/adb', version: '35.0.2', managed: true, looked: [], error: null })).toBe('installed by Mistel');
    expect(adbSourceLabel('/opt/adb', { path: '/opt/adb', version: null, managed: false, looked: [], error: null })).toBe('chosen by you');
    expect(adbSourceLabel(null, { path: '/sdk/adb', version: '35.0.2', managed: false, looked: [], error: null })).toBe('found on this computer');
    expect(adbSourceLabel(null, { path: null, version: null, managed: false, looked: [], error: null })).toBe('not found');

    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(2048)).toBe('2 KB');
    expect(formatBytes(5 * 1024 * 1024)).toBe('5.0 MB');
    expect(installProgressLine({ stage: 'downloading', doneBytes: 5 * 1024 * 1024, totalBytes: 10 * 1024 * 1024 })).toEqual({
      text: 'Downloading Android Platform Tools (5.0 MB of 10.0 MB)',
      pct: 50,
    });
    expect(installProgressLine({ stage: 'extracting', doneBytes: 25, totalBytes: 100 })).toEqual({
      text: 'Extracting files (25%)',
      pct: 25,
    });
    expect(installProgressLine({ stage: 'verifying', doneBytes: 0, totalBytes: null })).toEqual({
      text: 'Verifying adb',
      pct: 100,
    });
  });
});
