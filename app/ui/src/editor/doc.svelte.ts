import type { Backend, Check, Edit, FileError, Model, Parsed } from './api';

export interface DocOptions {
  /** Told each time the text becomes saved or unsaved. */
  onDirty?: (dirty: boolean) => void;
  /** Told when something goes wrong that the player should read. */
  onError?: (message: string) => void;
  /** Told once when a form change wrote a hand-written text in the library's layout. */
  onReformat?: () => void;
  /** Where unsaved text waits, so that it survives a closed window. */
  drafts?: { getItem(k: string): string | null; setItem(k: string, v: string): void; removeItem(k: string): void } | null;
  /** The dump folders the check reads code from. */
  dumps?: () => string[] | Promise<string[]>;
}

/** How long typing in the source waits before the form follows, and before the check runs, in ms. */
export const PARSE_WAIT = 250;
export const CHECK_WAIT = 300;

const DRAFT = 'mistel.draft:';

/**
 * One open cheat file. The text is what counts: the source view edits it, form changes go through the format
 * library (Backend.edit) and come back as new text, and the model the form shows is the text read again.
 */
export class Doc {
  readonly path: string;
  text = $state('');
  saved = $state('');
  /** The file as it last read; kept while the source has an error, so the form stays. */
  model = $state.raw<Model | null>(null);
  /** Why the text does not read now, or null. */
  error = $state.raw<FileError | null>(null);
  status = $state<'loading' | 'ready' | 'failed'>('loading');
  failure = $state('');
  view = $state<'form' | 'source'>('form');
  /** Index of the cheat in front. */
  sel = $state(0);
  /** Build picked in the check, or null for the file's first. */
  build = $state<string | null>(null);
  check = $state.raw<Check | null>(null);
  /** The cheat the check was made for. */
  checkedCheat = $state<number | null>(null);
  savedAt = $state<number | null>(null);
  ready: Promise<void>;

  #api: Backend;
  #opts: DocOptions;
  #queue: Promise<unknown> = Promise.resolve();
  #parseTimer: ReturnType<typeof setTimeout> | undefined;
  #checkTimer: ReturnType<typeof setTimeout> | undefined;
  #parseSeq = 0;
  #checkSeq = 0;
  #toldLayout = false;

  constructor(path: string, api: Backend, opts: DocOptions = {}) {
    this.path = path;
    this.#api = api;
    this.#opts = opts;
    this.ready = this.#load();
  }

  get dirty(): boolean {
    return this.text !== this.saved;
  }

  async #load(): Promise<void> {
    try {
      const file = await this.#api.read(this.path);
      this.saved = file.text;
      this.savedAt = file.modified;
      this.text = this.#opts.drafts?.getItem(DRAFT + this.path) ?? file.text;
      this.#apply(await this.#api.parse(this.text));
      this.status = 'ready';
      this.#changed();
    } catch (e) {
      this.failure = String(e);
      this.status = 'failed';
    }
  }

  #apply(p: Parsed): void {
    this.error = p.error;
    if (p.model) {
      this.model = p.model;
      if (this.sel >= p.model.cheats.length) this.sel = Math.max(0, p.model.cheats.length - 1);
    }
  }

  /** The source view's text changed: the form follows once typing pauses. */
  setText(text: string): void {
    if (text === this.text) return;
    this.text = text;
    clearTimeout(this.#parseTimer);
    this.#parseTimer = setTimeout(() => void this.#reparse(), PARSE_WAIT);
    this.#changed();
  }

  async #reparse(): Promise<void> {
    clearTimeout(this.#parseTimer);
    this.#parseTimer = undefined;
    const seq = ++this.#parseSeq;
    const text = this.text;
    const p = await this.#api.parse(text);
    if (seq === this.#parseSeq && text === this.text) this.#apply(p);
  }

  /** A form change. Changes run one after another, each on the text the one before left. */
  edit(change: Edit): Promise<void> {
    const run = async () => {
      // Source typing that has not been read yet goes first, so the change lands on it.
      if (this.#parseTimer !== undefined) await this.#reparse();
      const r = await this.#api.edit(this.text, change);
      this.text = r.text;
      this.#parseSeq++;
      this.#apply(r.parsed);
      if (change.op === 'addCheat') this.sel = r.cheat;
      if (r.reformatted && !this.#toldLayout) {
        this.#toldLayout = true;
        this.#opts.onReformat?.();
      }
      this.#changed();
    };
    const p = this.#queue.then(run).catch((e) => this.#opts.onError?.(String(e)));
    this.#queue = p;
    return p;
  }

  select(index: number): void {
    if (this.sel === index) return;
    this.sel = index;
    this.#scheduleCheck(0);
  }

  pickBuild(key: string): void {
    if (this.build === key) return;
    this.build = key;
    this.#scheduleCheck(0);
  }

  /** Runs the check again now, for example after a dump folder was added. */
  recheck(): void {
    this.#scheduleCheck(0);
  }

  /** Saves the text as it is, after the form changes still on their way. Returns whether it saved. */
  async save(): Promise<boolean> {
    await this.#queue;
    if (this.#parseTimer !== undefined) await this.#reparse();
    const text = this.text;
    try {
      await this.#api.save(this.path, text);
    } catch (e) {
      this.#opts.onError?.(`Not saved: ${e}`);
      return false;
    }
    this.saved = text;
    this.savedAt = Date.now();
    this.#changed();
    return true;
  }

  /** Reads the file again after something else wrote it (a release), where there is nothing unsaved to lose. */
  reload(): Promise<void> {
    if (this.dirty) return this.ready;
    this.ready = this.#load();
    return this.ready;
  }

  /** Leaves the unsaved text: its draft goes, the file stays as it was saved. */
  discard(): void {
    this.#opts.drafts?.removeItem(DRAFT + this.path);
    clearTimeout(this.#parseTimer);
    clearTimeout(this.#checkTimer);
  }

  #changed(): void {
    this.#opts.onDirty?.(this.dirty);
    this.#scheduleCheck(CHECK_WAIT);
  }

  #scheduleCheck(wait: number): void {
    clearTimeout(this.#checkTimer);
    this.#checkTimer = setTimeout(() => void this.#runCheck(), wait);
  }

  async #runCheck(): Promise<void> {
    const drafts = this.#opts.drafts;
    if (drafts) {
      try {
        if (this.dirty) drafts.setItem(DRAFT + this.path, this.text);
        else drafts.removeItem(DRAFT + this.path);
      } catch {
        // a full store keeps the draft in memory only
      }
    }
    const seq = ++this.#checkSeq;
    const cheat = this.sel;
    try {
      const c = await this.#api.check({ text: this.text, cheat, build: this.build, dumps: (await this.#opts.dumps?.()) ?? [] });
      if (seq !== this.#checkSeq) return;
      this.check = c;
      this.checkedCheat = cheat;
    } catch (e) {
      if (seq === this.#checkSeq) this.#opts.onError?.(`The check stopped: ${e}`);
    }
  }
}
