import { canAccept, canLeave, next, savedName, shorten, shown, step, takeList, undecided, type Decision, type Decisions } from './model';
import type { Backend, PortProgress, PortView, Source, Written } from './types';

/** One port of the window: its run, what it found, the player's decisions, and the file it wrote. */

export type Phase = 'idle' | 'running' | 'stopping' | 'done' | 'failed' | 'stopped' | 'writing' | 'written';

/** What a run reads. */
export interface Inputs {
  source: Source;
  old: string;
  new: string;
  /** The file's build key of the old main. */
  from: string | null;
  /** The version name of the new build, where the file does not have it. */
  version: string | null;
}

/** The questions a write asks the player, as the window asks them. */
export interface Ask {
  /** For a file on its own: replace it, save the result as a new file, or cancel. */
  replace(path: string, view: PortView): Promise<'replace' | 'save-as' | 'cancel'>;
  /** Where to save; null when the player cancels. The system's save dialog asks before it picks a file that is there. */
  saveAs(defaultPath: string): Promise<string | null>;
  /** Why the file must not be written now (it is open with changes), or null. */
  blocked(path: string): string | null;
}

export function message(e: unknown): string {
  return (e as { message?: string })?.message ?? String(e);
}

const kindOf = (e: unknown): string => (e as { kind?: string })?.kind ?? '';

/** The folder part of a path, with its separator. */
const folderOf = (p: string): string => p.slice(0, Math.max(p.lastIndexOf('/'), p.lastIndexOf('\\')) + 1);

export class PortRun {
  readonly run: string;
  phase = $state<Phase>('idle');
  progress = $state.raw<PortProgress | null>(null);
  view = $state.raw<PortView | null>(null);
  /** Why the run failed. */
  error = $state<string | null>(null);
  /** Why the last write failed; the result is still there to write. */
  writeError = $state<string | null>(null);
  written = $state.raw<Written | null>(null);
  decisions = $state<Decisions>({});
  /** The cheat in the inspector, by its index in the file. */
  sel = $state(0);
  /** The outcome kind the list shows, or all. */
  kind = $state('all');
  inputs: Inputs | null = null;

  #api: Backend;
  #saved: (d: Decisions) => void;
  #seq = 0;
  /** The attempt of the run going on, from a counter all runs of the window share. */
  #attempt = 0;
  #next: () => number;
  /** A write is being asked for or made: a second Ctrl S waits for it. */
  #writing = false;

  constructor(
    run: string,
    api: Backend,
    decisions: Decisions = {},
    saved: (d: Decisions) => void = () => {},
    next: () => number = counter(),
  ) {
    this.#next = next;
    this.run = run;
    this.#api = api;
    this.decisions = { ...decisions };
    this.#saved = saved;
  }

  get list() {
    return this.view ? shown(this.view, this.kind) : [];
  }

  get current() {
    return this.view?.cheats[this.sel] ?? null;
  }

  get busy(): boolean {
    return this.phase === 'running' || this.phase === 'stopping' || this.phase === 'writing';
  }

  /** The player made a decision that a write has not taken yet. */
  get unsaved(): boolean {
    return this.phase === 'done' && Object.keys(this.decisions).length > 0;
  }

  /** Runs the port. A run of a file that changed starts again from the file as it is. */
  async start(inputs: Inputs): Promise<void> {
    // a run never starts under a write that is asking where or writing
    if (this.busy || this.#writing) return;
    const seq = ++this.#seq;
    this.inputs = inputs;
    Object.assign(this, { phase: 'running', progress: null, error: null, writeError: null, written: null });
    try {
      this.#attempt = this.#next();
      const v = await this.#api.run({ run: this.run, ...inputs, attempt: this.#attempt });
      if (seq !== this.#seq) return;
      // decisions for cheats the file no longer has are dropped
      const ids = new Set(v.cheats.map((c) => c.id));
      const kept = Object.fromEntries(Object.entries(this.decisions).filter(([id]) => ids.has(id)));
      this.view = shorten(v);
      this.decisions = kept;
      this.kind = 'all';
      this.sel = v.cheats.findIndex((c) => !c.good) >= 0 ? v.cheats.findIndex((c) => !c.good) : 0;
      this.phase = 'done';
      this.#saved($state.snapshot(this.decisions));
    } catch (e) {
      if (seq !== this.#seq) return;
      if (kindOf(e) === 'cancelled') {
        this.phase = 'stopped';
      } else {
        this.phase = 'failed';
        this.error = message(e);
      }
    }
  }

  /** Stops the run between two cheats. */
  async stop(): Promise<void> {
    if (this.phase !== 'running') return;
    this.phase = 'stopping';
    await this.#api.stop(this.run);
  }

  hear(p: PortProgress): void {
    // a late event of a run that was stopped belongs to that run, not to the one after it
    if (p.run !== this.run || p.attempt !== this.#attempt) return;
    if (this.phase === 'running' || this.phase === 'stopping') this.progress = p;
  }

  /** Sets a cheat's decision, where it means something for that cheat, and moves on to the next one. */
  decide(index: number, d: Decision, move = true): boolean {
    const c = this.view?.cheats[index];
    if (!c || this.phase !== 'done') return false;
    if (d === 'accept' && !canAccept(c)) return false;
    if (d === 'leave' && !canLeave(c) && c.good) return false;
    this.decisions[c.id] = d;
    this.#saved($state.snapshot(this.decisions));
    if (move) this.sel = next(this.list, index);
    return true;
  }

  /** Leaves out every cheat that waits for a decision. */
  leaveRest(): number {
    if (!this.view || this.phase !== 'done') return 0;
    const rest = undecided(this.view, this.decisions);
    for (const c of rest) this.decisions[c.id] = 'leave';
    this.#saved($state.snapshot(this.decisions));
    return rest.length;
  }

  move(by: 1 | -1): void {
    this.sel = step(this.list, this.sel, by);
  }

  /** Shows only one kind; the selection stays where it is in the list, or goes to the first. */
  filter(kind: string): void {
    this.kind = kind;
    const list = this.list;
    if (list.length && !list.some((c) => c.index === this.sel)) this.sel = list[0].index;
  }

  /** Writes the result with the decisions, after the player said where. Returns what was written, or null. */
  async write(ask: Ask): Promise<Written | null> {
    const v = this.view;
    if (!v || this.phase !== 'done' || this.#writing) return null;
    this.#writing = true;
    this.writeError = null;
    try {
      const t = await this.#api.target(this.run);
      let to = t.path;
      let replace = t.exists;
      if (t.inPack) {
        const p = await ask.saveAs(t.path);
        if (!p) return null;
        [to, replace] = [p, true];
      } else {
        const answer = await ask.replace(t.path, v);
        if (answer === 'cancel') return null;
        if (answer === 'save-as') {
          const p = await ask.saveAs(folderOf(t.path) + savedName(v.file, v.new.version));
          if (!p) return null;
          [to, replace] = [p, true];
        }
      }
      const why = ask.blocked(to);
      if (why) {
        this.writeError = why;
        return null;
      }
      // the questions took a while: write only what is still the result in front
      if (this.phase !== 'done' || this.view !== v) return null;
      this.phase = 'writing';
      const w = await this.#api.write({ run: this.run, take: takeList(v, this.decisions), to, replace });
      this.written = w;
      this.phase = 'written';
      return w;
    } catch (e) {
      if (this.phase === 'writing') this.phase = 'done';
      this.writeError = message(e);
      return null;
    } finally {
      this.#writing = false;
    }
  }

  /** Fix by hand: the cheat is written with what the port found, then fixed in the editor. A write that does not
   * happen (a question cancelled, a failure) leaves the decision as it was. */
  async fix(index: number, ask: Ask): Promise<Written | null> {
    const c = this.view?.cheats[index];
    if (!c) return null;
    const before = this.decisions[c.id];
    if (!this.decide(index, 'fix', false)) return null;
    const w = await this.write(ask);
    if (!w) {
      if (before) this.decisions[c.id] = before;
      else delete this.decisions[c.id];
      this.#saved($state.snapshot(this.decisions));
    }
    return w;
  }

  /** Lets go of the result on the Rust side; a run going on stops. */
  async forget(): Promise<void> {
    this.#seq++;
    await this.#api.forget(this.run);
  }
}

/** The ports of the window, by tab key, and the one listener of their progress. */
/** A count from 1, one more each call. */
function counter(): () => number {
  let n = 0;
  return () => ++n;
}

export class Ports {
  /** One count of runs for every tab, so that a tab opened again never takes the number of a run before it. */
  #attempts = counter();
  #runs = new Map<string, PortRun>();
  #api: Backend;
  #listening: Promise<unknown> | null = null;

  constructor(api: Backend) {
    this.#api = api;
  }

  get api(): Backend {
    return this.#api;
  }

  /** The run of a tab, made the first time it is asked for. */
  of(run: string, decisions: Decisions = {}, saved?: (d: Decisions) => void): PortRun {
    let r = this.#runs.get(run);
    if (!r) {
      r = new PortRun(run, this.#api, decisions, saved, this.#attempts);
      this.#runs.set(run, r);
    }
    this.#listening ??= this.#api.listen((p) => this.#runs.get(p.run)?.hear(p)).catch(() => (this.#listening = null));
    return r;
  }

  has(run: string): boolean {
    return this.#runs.has(run);
  }

  async drop(run: string): Promise<void> {
    const r = this.#runs.get(run);
    this.#runs.delete(run);
    await (r ? r.forget() : this.#api.forget(run));
  }
}
