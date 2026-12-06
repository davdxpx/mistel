import type { KeyValueStore } from '$lib/workspace.svelte';
import { failureCode, failureText, type Back, type Backend, type DumpInfo, type Found, type Job, type JobResult } from './api';
import { AUTO, dumpFor, plan, resolve, stemFor, titleFor, type Choices, type Ref } from './plan';

/**
 * reading: being looked into; idle: waiting to convert (or needing something first); running: converting;
 * done: its file is made; merged: its sources went into another row's file; failed; stopped: the player stopped it.
 */
export type ItemState = 'reading' | 'idle' | 'running' | 'done' | 'merged' | 'failed' | 'stopped';

/** One row of the queue: a dropped or picked file, folder, ZIP or pack. */
export interface Item {
  id: number;
  path: string;
  name: string;
  found: Found | null;
  state: ItemState;
  /** Why it failed. */
  message: string | null;
  choices: Choices;
  progress: { done: number; total: number } | null;
  /** The results its sources went into. */
  results: number[];
  /** The row whose file holds all of this row's sources. */
  mergedInto: number | null;
}

/** One file the queue made. */
export interface Result {
  id: number;
  job: Job;
  owner: number;
  items: number[];
  refs: Ref[];
  data: JobResult;
  /** Where it was saved; for a plain .mncf file, the file itself. */
  saved: string | null;
  saveError: string | null;
}

export interface Settings {
  /** The author to name where a source credits nobody. */
  author: string;
  values: boolean;
  asm: boolean;
  exclude: boolean;
  /** Several versions of one game become one file. */
  merge: boolean;
  saveTo: 'beside' | 'folder';
  folder: string;
}

export const DEFAULTS: Settings = {
  author: '',
  values: true,
  asm: true,
  exclude: false,
  merge: true,
  saveTo: 'beside',
  folder: '',
};

const KEY = 'mistel.convert';

function loadSettings(store: KeyValueStore | null): Settings {
  try {
    const raw = JSON.parse(store?.getItem(KEY) ?? 'null');
    if (!raw || typeof raw !== 'object') return { ...DEFAULTS };
    const out = { ...DEFAULTS };
    for (const k of Object.keys(DEFAULTS) as (keyof Settings)[]) {
      if (typeof raw[k] === typeof DEFAULTS[k]) (out as Record<string, unknown>)[k] = raw[k];
    }
    if (out.saveTo !== 'beside' && out.saveTo !== 'folder') out.saveTo = 'beside';
    if (out.saveTo === 'folder' && !out.folder) out.saveTo = 'beside';
    return out;
  } catch {
    return { ...DEFAULTS };
  }
}

/** The Import screen's queue: rows in, one file after another out, with progress, Done, Merged in and errors. */
export class Queue {
  items = $state<Item[]>([]);
  results = $state<Result[]>([]);
  dumps = $state<DumpInfo[]>([]);
  settings = $state<Settings>({ ...DEFAULTS });
  running = $state(false);
  selected = $state<number | null>(null);
  #api: Backend;
  #store: KeyValueStore | null;
  #folders: () => string[] | Promise<string[]>;
  #ids = 0;
  #jobs = 0;
  #stopping = false;

  constructor(api: Backend, store: KeyValueStore | null, folders: () => string[] | Promise<string[]>) {
    this.#api = api;
    this.#store = store;
    this.#folders = folders;
    this.settings = loadSettings(store);
  }

  item(id: number | null): Item | undefined {
    return this.items.find((i) => i.id === id);
  }

  get selectedItem(): Item | undefined {
    return this.item(this.selected);
  }

  /** What a row still needs before it converts, or null. */
  need(it: Item): string | null {
    if (!it.found || !it.found.sources.length) return null;
    return resolve(it.found, it.choices, this.dumps).need;
  }

  /** The rows that convert on the next run. */
  get ready(): Item[] {
    return this.items.filter((i) => (i.state === 'idle' || i.state === 'stopped') && !!i.found?.sources.length && !this.need(i));
  }

  resultsOf(it: Item): Result[] {
    return this.results.filter((r) => it.results.includes(r.id));
  }

  saveSettings(): void {
    try {
      this.#store?.setItem(KEY, JSON.stringify($state.snapshot(this.settings)));
    } catch {
      // a full store keeps the settings for this session only
    }
  }

  async refreshDumps(fresh = false): Promise<void> {
    try {
      this.dumps = await this.#api.dumps(await this.#folders(), fresh);
    } catch {
      this.dumps = [];
    }
  }

  /** Adds rows for paths not in the queue yet and looks into them; a path already there is selected. */
  async add(paths: string[]): Promise<void> {
    const known = paths.map((p) => this.items.find((i) => i.path === p)).find(Boolean);
    const fresh = [...new Set(paths)].filter((p) => !this.items.some((i) => i.path === p));
    if (!fresh.length) {
      if (known) this.selected = known.id;
      return;
    }
    const ids = fresh.map((path) => {
      const id = ++this.#ids;
      this.items.push({
        id, path, name: path.split(/[\\/]/).filter(Boolean).pop() ?? path, found: null, state: 'reading', message: null,
        choices: { code: AUTO, version: '', gameId: '' }, progress: null, results: [], mergedInto: null,
      });
      return id;
    });
    if (this.item(this.selected) === undefined) this.selected = ids[0];
    let found: Found[];
    try {
      found = await this.#api.inspect(fresh);
    } catch (e) {
      for (const id of ids) {
        const it = this.item(id);
        if (it) Object.assign(it, { state: 'failed', message: failureText(e) });
      }
      return;
    }
    found.forEach((f, i) => {
      const it = this.item(ids[i]);
      if (!it) return;
      it.found = f;
      it.name = f.name;
      it.state = f.sources.length ? 'idle' : 'failed';
      it.message = f.sources.length ? null : (f.error ?? f.skipped[0]?.why ?? 'No cheat files in it');
    });
  }

  /** Takes a row out of the queue; not while it converts. Its file stays where it was saved. */
  remove(id: number): void {
    const at = this.items.findIndex((i) => i.id === id);
    if (at < 0 || this.items[at].state === 'running') return;
    this.items.splice(at, 1);
    if (this.selected === id) this.selected = (this.items[at] ?? this.items[at - 1])?.id ?? null;
  }

  /** A changed choice: a row that had run converts again on the next run. */
  choose(id: number, change: Partial<Choices>): void {
    const it = this.item(id);
    if (!it || it.state === 'running' || it.state === 'reading') return;
    it.choices = { ...it.choices, ...change };
    if (it.state !== 'idle') {
      it.state = 'idle';
      it.message = null;
    }
  }

  stop(): void {
    if (!this.running) return;
    this.#stopping = true;
    void this.#api.stop().catch(() => false);
  }

  /** Converts every ready row, one file after another, and saves each file as the settings say. */
  async run(): Promise<void> {
    if (this.running) return;
    const rows = this.ready;
    if (!rows.length) return;
    this.running = true;
    this.#stopping = false;
    const jobs = plan(
      rows.map((it) => ({ id: it.id, resolved: resolve(it.found!, it.choices, this.dumps) })),
      this.settings.merge,
    );
    for (const it of rows) Object.assign(it, { state: 'idle', message: null, results: [], mergedInto: null, progress: null });
    const owners = new Map<number, number[]>();
    const owned = new Map<number, number>();
    for (const j of jobs) owned.set(j.owner, (owned.get(j.owner) ?? 0) + 1);
    let unlisten = () => {};
    try {
      unlisten = await this.#api.progress((p) => {
        for (const id of owners.get(p.job) ?? []) {
          const it = this.item(id);
          if (it) it.progress = { done: p.done, total: p.total };
        }
      });
    } catch {
      // the rows show no progress, they still convert
    }
    const left = new Map<number, number>();
    for (const j of jobs) for (const id of j.items) left.set(id, (left.get(id) ?? 0) + 1);
    try {
      for (const pj of jobs) {
        if (this.#stopping) break;
        const id = ++this.#jobs;
        owners.set(id, pj.items);
        const owner = this.item(pj.owner);
        for (const iid of pj.items) {
          const it = this.item(iid);
          if (it && it.state !== 'failed') it.state = 'running';
        }
        const job: Job = {
          id,
          sources: pj.sources,
          gameId: pj.gameId,
          name: owner ? titleFor(owner.name) : null,
          origin: owner?.name ?? null,
          author: this.settings.author.trim() || null,
          values: this.settings.values,
          asm: this.settings.asm,
          exclude: this.settings.exclude,
        };
        let stopped = false;
        try {
          const data = await this.#api.run($state.snapshot(job) as Job);
          const r: Result = { id, job, owner: pj.owner, items: pj.items, refs: pj.refs, data, saved: null, saveError: null };
          await this.#save(r, (owned.get(pj.owner) ?? 1) > 1);
          this.results.push(r);
          for (const iid of pj.items) this.item(iid)?.results.push(id);
        } catch (e) {
          stopped = failureCode(e) === 'stopped';
          for (const iid of pj.items) {
            const it = this.item(iid);
            if (!it) continue;
            it.state = stopped ? 'stopped' : 'failed';
            it.message = stopped ? null : failureText(e);
          }
        }
        for (const iid of pj.items) {
          left.set(iid, (left.get(iid) ?? 1) - 1);
          if (left.get(iid) === 0) this.#settle(iid, jobs.filter((j) => j.items.includes(iid)).map((j) => j.owner));
        }
        if (stopped) break;
      }
    } finally {
      unlisten();
      for (const it of rows) {
        it.progress = null;
        if (it.state === 'idle' || it.state === 'running') it.state = 'stopped';
      }
      this.running = false;
      this.#stopping = false;
    }
  }

  /** A row all of whose files ran: Done where it made one of them, Merged in where others made them all. */
  #settle(id: number, owners: number[]): void {
    const it = this.item(id);
    if (!it || it.state === 'failed' || it.state === 'stopped') return;
    if (owners.every((o) => o !== id)) {
      it.state = 'merged';
      it.mergedInto = owners[0];
    } else {
      it.state = 'done';
    }
  }

  async #save(r: Result, several: boolean): Promise<void> {
    const lone = r.job.sources.length === 1 ? r.job.sources[0].file : null;
    if (lone?.kind === 'mncf' && !lone.entry) {
      r.saved = lone.path;
      return;
    }
    const owner = this.item(r.owner);
    let name = stemFor(lone?.kind === 'mncf' ? (lone.entry ?? lone.name) : (owner?.name ?? ''), r.data);
    if (several && lone?.kind !== 'mncf') name = `${name} ${r.data.gameName ?? r.data.gameId}`;
    const folder = this.settings.saveTo === 'folder';
    try {
      const s = await this.#api.save({
        text: r.data.text,
        beside: folder ? null : (owner?.path ?? null),
        folder: folder ? this.settings.folder || null : null,
        name,
      });
      r.saved = s.path;
    } catch (e) {
      r.saveError = failureText(e);
    }
  }

  /** Saves a file again where saving failed, now that the settings may say another place. */
  async retrySave(r: Result): Promise<void> {
    r.saveError = null;
    await this.#save(r, false);
  }

  /** Every build of a file as `<build ID>.txt` in the folder, with each cheat's own Atmosphère code. */
  back(r: Result, folder: string, replace: boolean): Promise<Back> {
    const dumps: [string, string][] = [];
    for (const b of r.data.builds) {
      const hit = b.buildId ? dumpFor(b.buildId, this.dumps, false) : null;
      if (hit) dumps.push([b.key, hit.dump.path]);
    }
    return this.#api.back({ text: r.data.text, folder, dumps, sources: $state.snapshot(r.job.sources), replace });
  }
}
