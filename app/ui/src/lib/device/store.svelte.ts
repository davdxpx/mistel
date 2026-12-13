import { SvelteMap } from 'svelte/reactivity';
import { status } from '$lib/status.svelte';
import { toasts } from '$lib/toasts.svelte';
import { tauriDevice, type DeviceBackend } from './api';
import { applyLog, deviceName, gate, isLoadLine, keep, runsHere, type Control, type Live } from './model';
import type { CheatRow, Discovery, InstallProgress, LogLine, SourceRef, Target, TestState } from './types';

const KEY = 'mistel.device';

function load(): { adb: string | null; serial: string | null; pkg: string | null } {
  try {
    const raw = JSON.parse(globalThis.localStorage?.getItem(KEY) ?? 'null');
    const str = (v: unknown) => (typeof v === 'string' && v ? v : null);
    if (raw) return { adb: str(raw.adb), serial: str(raw.serial), pkg: str(raw.pkg) };
  } catch {
    // a broken entry is the same as none
  }
  return { adb: null, serial: null, pkg: null };
}

/** How often the screen looks again: devices, the state while a game runs, the state otherwise, the frame rate. */
export const EVERY = { devices: 4000, running: 2000, idle: 8000, fps: 10000 };

/** The Test screen's state: the device, the source, what the device says, and the live log. */
export class DeviceStore {
  adb = $state<string | null>(null);
  serial = $state<string | null>(null);
  pkg = $state<string | null>(null);
  source = $state<SourceRef | null>(null);
  /** The game, where a pack holds several. */
  game = $state<string | null>(null);
  discovery = $state<Discovery | null>(null);
  test = $state<TestState | null>(null);
  error = $state<string | null>(null);
  busy = $state<null | 'push' | 'start' | 'stop' | 'connect' | 'cheat' | 'install-adb' | 'remove-adb' | 'restart-adb' | 'reconnect' | 'disconnect' | 'wifi'>(null);
  installProgress = $state<InstallProgress | null>(null);
  pairedHint = $state<string | null>(null);
  log = $state<LogLine[]>([]);
  live = new SvelteMap<string, Live>();
  fps = $state<number | null>(null);
  control = $state<Control>('unknown');
  /** When the copy of the save the running game plays on was taken (ms), for a start from here. */
  copyAt = $state<number | null>(null);
  /** The form to connect a device over the network shows beside a connected one too. */
  connectOpen = $state(false);
  /** Switches set from here, until the device's state shows them. */
  pending = new SvelteMap<string, boolean>();

  gate = $derived(gate(this.discovery, this.serial, this.pkg, this.source !== null));
  /** The device and build the screen works with, as one word: effects that follow it start again only when it changes. */
  targetKey = $derived(this.gate && 'app' in this.gate ? `${this.gate.device.serial}|${this.gate.app.package}` : '');
  sourceKey = $derived(this.source ? `${this.source.path}|${this.source.inPack ?? ''}|${this.game ?? ''}` : '');
  running = $derived(this.current !== null && runsHere(this.current));
  /** The device, build and file the state in `test` was read for. */
  testKey = $state('');
  /** What the state is read for now: an answer for another one is not shown. */
  get stateKey(): string {
    return `${this.targetKey}#${this.sourceKey}`;
  }
  /** The state shown belongs to the device and file chosen now. */
  get current(): TestState | null {
    return this.test && this.testKey === this.stateKey ? this.test : null;
  }

  private said = new Set<string>();

  constructor(private api: DeviceBackend = tauriDevice) {
    const s = load();
    this.adb = s.adb;
    this.serial = s.serial;
    this.pkg = s.pkg;
  }

  get target(): Target | null {
    const g = this.gate;
    if (!g || !('app' in g) || g.kind === 'release-only') return null;
    return { serial: g.device.serial, package: g.app.package, clockSkew: g.device.clockSkew };
  }

  private save(): void {
    try {
      globalThis.localStorage?.setItem(KEY, JSON.stringify({ adb: this.adb, serial: this.serial, pkg: this.pkg }));
    } catch {
      // kept for this session only
    }
  }

  choose(serial: string | null, pkg: string | null): void {
    this.serial = serial;
    this.pkg = pkg;
    this.save();
  }

  chooseAdb(path: string | null): void {
    this.adb = path;
    this.save();
    void this.discover();
  }

  private applyDiscovery(d: Discovery): void {
    this.discovery = d;
    const ready = d.devices.find((x) => x.reach === 'ready');
    status.device = ready ? deviceName(ready) : null;
  }

  async discover(): Promise<void> {
    try {
      this.applyDiscovery(await this.api.discover(this.adb));
    } catch (e) {
      this.discovery = { adb: { path: this.adb, version: null, managed: false, looked: [], error: String(e) }, devices: [], found: [] };
    }
  }

  /** Looks for devices now and every few seconds, until the returned function is called. */
  watchDevices(): () => void {
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = async () => {
      await this.discover();
      if (alive) timer = setTimeout(tick, EVERY.devices);
    };
    void tick();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }

  /** Reads the device's state for the source now. */
  async refresh(): Promise<void> {
    const t = this.target;
    const s = this.source;
    if (!t || !s) return;
    const key = this.stateKey;
    try {
      const next = await this.api.state(this.adb, t, s, this.game);
      // the device or the file changed while it was read: this answer is for the one before
      if (key !== this.stateKey) return;
      this.testKey = key;
      // a switch set from here shows until the device's file says the same
      for (const [key, on] of this.pending) {
        if (next.cheats.some((c) => c.key === key && c.on === on)) this.pending.delete(key);
      }
      this.test = next;
      this.error = null;
    } catch (e) {
      if (key === this.stateKey) this.error = String(e);
    }
  }

  /** Wakes Peanuts' control door once per device and build, then reads the state often while the game runs. */
  watchState(): () => void {
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const t = this.target;
    // another device or file: the last one's state is not this one's
    this.test = null;
    this.error = null;
    const tick = async () => {
      if (t && !this.said.has(this.targetKey)) {
        this.said.add(this.targetKey);
        const h = await this.api.hello(this.adb, t).catch(() => null);
        if (h?.envLeft) toasts.show(h.envLeft, 'warn');
      }
      await this.refresh();
      if (alive) timer = setTimeout(tick, this.running ? EVERY.running : EVERY.idle);
    };
    void tick();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }

  /** Follows the device's log for the screen. */
  followLog(serial: string): () => void {
    this.log = [];
    this.live.clear();
    this.fps = null;
    this.control = 'unknown';
    let stop: (() => void) | null = null;
    let alive = true;
    this.api
      .logStart(this.adb, serial, (l) => this.take(l), () => {
        if (alive) this.take({ time: '', text: "The device's log ended: open the screen again or connect the device again", kind: 'warn', cheat: null, off: false, fps: null, show: true });
      })
      .then((s) => (alive ? (stop = s) : s()))
      .catch((e) => toasts.show(`The device's log cannot be read: ${e}`, 'warn'));
    return () => {
      alive = false;
      stop?.();
    };
  }

  take(l: LogLine): void {
    if (l.fps !== null) this.fps = l.fps;
    if (!l.show) return;
    if (isLoadLine(l)) this.live.clear();
    applyLog(this.live, l);
    this.log = keep(this.log, l);
  }

  /** Asks the running game for its frame rate every few seconds. */
  watchFps(): () => void {
    const t = this.target;
    if (!t) return () => {};
    const id = setInterval(() => void this.api.stats(this.adb, t).catch(() => undefined), EVERY.fps);
    void this.api.stats(this.adb, t).catch(() => undefined);
    return () => clearInterval(id);
  }

  /**
   * Pushes the source. A copy on the device that is newer than the file is replaced only with `replaceNewer`; without
   * it the answer is 'newer', so the screen can ask first.
   */
  async push(replaceNewer = false): Promise<'done' | 'newer' | 'failed'> {
    const t = this.target;
    if (!t || !this.source || this.busy) return 'failed';
    this.busy = 'push';
    try {
      const n = await this.api.push(this.adb, t, this.source, this.game, replaceNewer);
      const later = this.running ? ' Peanuts reads it at the next start of the game.' : '';
      toasts.show(`Pushed: ${n} ${n === 1 ? 'version' : 'versions'} of the game.${later}`, 'ok');
      await this.refresh();
      return 'done';
    } catch (e) {
      if (String(e).startsWith('newer:')) return 'newer';
      toasts.show(`Not pushed: ${e}`, 'bad');
      return 'failed';
    } finally {
      this.busy = null;
    }
  }

  async startStop(): Promise<void> {
    const t = this.target;
    // the game of the file and device chosen now, never one read for another
    const s = this.current;
    if (!t || !s || this.busy) return;
    const start = !this.running;
    this.busy = start ? 'start' : 'stop';
    try {
      if (start) this.copyAt = null;
      const r = await this.api.game(this.adb, t, s.file.gameId, start);
      if (r.ok && r.saveCopy) this.copyAt = Date.now();
      if (r.envLeft) toasts.show(r.envLeft, 'warn');
      if (r.ok) toasts.show(start ? (r.saveCopy ? 'The game starts on the device, on a copy of its save' : 'The game starts on the device') : 'The game was stopped', 'ok');
      else toasts.show(r.message ?? r.error ?? 'Peanuts refused', 'bad');
      await this.refresh();
    } catch (e) {
      toasts.show(String(e), 'bad');
    } finally {
      this.busy = null;
    }
  }

  async flip(row: CheatRow, on: boolean): Promise<void> {
    const t = this.target;
    const s = this.current;
    if (!t || !s || !row.key || this.busy) return;
    this.busy = 'cheat';
    try {
      const r = await this.api.cheat(this.adb, t, s.file.gameId, row.key, on);
      if (r.missing) {
        this.control = 'missing';
        toasts.show('This Peanuts build cannot switch cheats from a computer yet: use the in-game panel', 'warn');
      } else if (r.ok) {
        this.control = 'ready';
        this.pending.set(row.key, on);
      } else {
        toasts.show(r.message ?? r.error ?? 'Peanuts refused', 'bad');
      }
    } catch (e) {
      toasts.show(String(e), 'bad');
    } finally {
      this.busy = null;
    }
  }

  async connect(address: string, code?: string): Promise<'connected' | 'paired' | 'failed'> {
    if (this.busy) return 'failed';
    this.busy = 'connect';
    try {
      if (code) {
        const res = await this.api.pair(this.adb, address, code);
        await this.discover();
        if (res.connected) {
          this.pairedHint = null;
          toasts.show(res.message, 'ok');
          return 'connected';
        }
        this.connectOpen = true;
        this.pairedHint = res.message;
        toasts.show(res.message, 'info');
        return 'paired';
      }
      toasts.show(await this.api.connect(this.adb, address), 'ok');
      this.pairedHint = null;
      await this.discover();
      return 'connected';
    } catch (e) {
      toasts.show(String(e), 'bad');
      return 'failed';
    } finally {
      this.busy = null;
    }
  }

  async installAdb(): Promise<boolean> {
    if (this.busy) return false;
    this.busy = 'install-adb';
    this.installProgress = { stage: 'downloading', doneBytes: 0, totalBytes: null };
    try {
      const res = await this.api.installAdb((p) => {
        this.installProgress = p;
      });
      if (this.adb !== null) {
        this.adb = null;
        this.save();
      }
      await this.discover();
      toasts.show(res.version ? `Installed adb ${res.version}` : 'Installed adb', 'ok');
      return true;
    } catch (e) {
      const msg = String(e);
      toasts.show(msg.toLowerCase().includes('cancelled') ? 'adb installation was cancelled' : `Could not install adb: ${msg}`, msg.toLowerCase().includes('cancelled') ? 'info' : 'bad');
      return false;
    } finally {
      this.busy = null;
      this.installProgress = null;
    }
  }

  async cancelInstallAdb(): Promise<void> {
    await this.api.cancelInstallAdb().catch(() => false);
  }

  async removeAdb(): Promise<void> {
    if (this.busy) return;
    this.busy = 'remove-adb';
    try {
      await this.api.removeAdb();
      await this.discover();
      toasts.show("Removed Mistel's adb", 'info');
    } catch (e) {
      toasts.show(`Could not remove adb: ${e}`, 'bad');
    } finally {
      this.busy = null;
    }
  }

  async restartAdb(): Promise<void> {
    if (this.busy) return;
    this.busy = 'restart-adb';
    try {
      this.applyDiscovery(await this.api.restartAdb(this.adb));
      toasts.show('Restarted the adb server', 'ok');
    } catch (e) {
      toasts.show(`Could not restart adb server: ${e}`, 'bad');
    } finally {
      this.busy = null;
    }
  }

  async reconnectOffline(): Promise<void> {
    if (this.busy) return;
    this.busy = 'reconnect';
    try {
      this.applyDiscovery(await this.api.reconnectOffline(this.adb));
      toasts.show('Asked offline devices to reconnect', 'ok');
    } catch (e) {
      toasts.show(`Could not reconnect offline devices: ${e}`, 'bad');
    } finally {
      this.busy = null;
    }
  }

  async disconnect(address: string): Promise<void> {
    if (this.busy) return;
    this.busy = 'disconnect';
    try {
      this.applyDiscovery(await this.api.disconnect(this.adb, address));
      toasts.show(`Disconnected ${address}`, 'info');
    } catch (e) {
      toasts.show(`Could not disconnect ${address}: ${e}`, 'bad');
    } finally {
      this.busy = null;
    }
  }

  async enableWifi(serial: string): Promise<void> {
    if (this.busy) return;
    this.busy = 'wifi';
    try {
      const addr = await this.api.enableWifi(this.adb, serial);
      await this.discover();
      toasts.show(`Connected over Wi-Fi at ${addr}`, 'ok');
    } catch (e) {
      toasts.show(`Could not switch to Wi-Fi: ${e}`, 'bad');
    } finally {
      this.busy = null;
    }
  }
}

export const device = new DeviceStore();
