import type { CoreError, Index } from '../library/types';
import { defaultKeys } from '../settings/model';
import type { KeyRow } from '../settings/api';
import { toasts } from '../toasts.svelte';
import { tauriRelease, type Draft, type Opened, type Outcome, type Preview, type ReleaseBackend, type Source, type Written } from './api';
import { defaultPrevious, packPath, packsHolding, previousChoices, rowsOf, type Choice, type FileRow } from './model';

const message = (e: unknown): string => {
  const m = (e as CoreError)?.message ?? String(e);
  // a sentence starts with a capital; a message that starts with a file name keeps it as it is
  return /^[a-z]+ /.test(m) ? m.charAt(0).toUpperCase() + m.slice(1) : m;
};

/** A file that goes into the pack opened (Port's result): in place of the pack's file at `inPack`. */
export interface TakeInFile {
  file: string;
  inPack: string | null;
}

/** How long typing pauses before the release is worked out again. */
const WAIT = 250;

/** The Release screen's state: what is released, what the player chose, and the release the backend worked out. */
export class ReleaseStore {
  /** The file or pack opened; null for a new pack or nothing yet. */
  opened = $state<Opened | null>(null);
  /** A new pack is being made. */
  creating = $state(false);
  choices = $state<Choice[]>([]);
  previous = $state<Source | null>(null);
  text = $state('');
  renamed = $state<[string, string][]>([]);
  fixed = $state<string[]>([]);
  id = $state('');
  url = $state('');
  keys = $state<string[]>([]);
  /** The player picked keys themselves: a new version players have no longer changes them. */
  keysTouched = false;
  /** The player chose the packs to update themselves: packs found later are not ticked for them. */
  packsTouched = false;
  name = $state('');
  authors = $state('');
  about = $state('');
  files = $state<FileRow[]>([]);
  packs = $state<string[]>([]);
  /** Why a pack that holds the file cannot take it, by path; checked by Rust with the player's keys. */
  packUse = $state<Record<string, string | null>>({});
  #packSeq = 0;
  /** Counts what was opened: `opened` holds a proxy of what the backend gave, never the object itself. */
  #opens = 0;
  preview = $state<Preview | null>(null);
  error = $state<string | null>(null);
  busy = $state<'open' | 'write' | null>(null);
  result = $state<Written | null>(null);
  #timer: ReturnType<typeof setTimeout> | undefined;
  #seq = 0;

  constructor(private api: ReleaseBackend = tauriRelease) {}

  get active(): boolean {
    return this.opened !== null || this.creating;
  }

  get pack(): boolean {
    return this.creating || (this.opened?.pack ?? false);
  }

  get draft(): Draft {
    return {
      path: this.opened?.path ?? null,
      pack: this.pack,
      previous: this.previous ? $state.snapshot(this.previous) : null,
      text: this.text,
      renamed: $state.snapshot(this.renamed),
      fixed: $state.snapshot(this.fixed),
      id: this.id.trim() || null,
      url: this.url.trim() || null,
      keys: $state.snapshot(this.keys),
      name: this.name,
      authors: this.authors.split(',').map((a) => a.trim()).filter(Boolean),
      about: this.about,
      files: this.files.map((f) => ({ path: f.path, from: $state.snapshot(f.from) })),
      packs: $state.snapshot(this.packs),
    };
  }

  #reset(): void {
    clearTimeout(this.#timer);
    this.#seq++;
    this.#opens++;
    Object.assign(this, { opened: null, creating: false, choices: [], previous: null, text: '', renamed: [], fixed: [], id: '', url: '', keys: [] });
    Object.assign(this, { name: '', authors: '', about: '', files: [], packs: [], packUse: {}, preview: null, error: null, result: null });
    this.keysTouched = false;
    this.packsTouched = false;
  }

  /**
   * Opens a cheat file or a pack for its next version. For a pack, `takeIn` is a file that goes into it: in place of
   * the pack's file at `inPack`, or added where the pack has none there.
   */
  async open(path: string, own: KeyRow[], index: Index | null, takeIn: TakeInFile | null = null): Promise<boolean> {
    if (this.busy) return false;
    this.#reset();
    const mine = this.#seq;
    this.busy = 'open';
    try {
      const o = await this.api.open(path);
      // a new pack or another file came first while this one was read
      if (mine !== this.#seq) return false;
      this.opened = o;
      this.url = o.url ?? '';
      this.name = o.name;
      this.authors = o.authors.join(', ');
      this.about = o.about ?? '';
      this.files = rowsOf(o.files);
      this.withIndex(index, own);
      if (o.pack) this.previous = { path: o.path, inPack: null };
      this.keys = defaultKeys(own, this.choices.find((c) => this.#is(c.source))?.keyIds ?? null);
      if (o.pack && takeIn) this.#takeInFile(takeIn);
      await this.refresh();
      return true;
    } catch (e) {
      this.error = message(e);
      return false;
    } finally {
      this.busy = null;
    }
  }

  #is(s: Source): boolean {
    return !!this.previous && s.path === this.previous.path && (s.inPack ?? null) === (this.previous.inPack ?? null);
  }

  /** The library's index came (or changed): the versions players may have, and the default among them. */
  withIndex(index: Index | null, own: KeyRow[]): void {
    const o = this.opened;
    if (!o) return;
    const had = this.previous;
    this.choices = previousChoices(o, index);
    // the packs of yours that hold this file are ticked, as the board has it, until you choose yourself
    void this.#checkPacks(o, index, own);
    if (!had && !o.pack) {
      this.previous = defaultPrevious(this.choices)?.source ?? null;
      if (!this.keysTouched) this.keys = defaultKeys(own, this.choices.find((c) => this.#is(c.source))?.keyIds ?? null);
    }
  }

  /**
   * The packs of yours that hold the file, each checked by Rust: only one that is unsigned or verified by your key, with
   * every file whole, is offered; the others say why. Ticked as found until you choose yourself.
   */
  async #checkPacks(o: Opened, index: Index | null, own: KeyRow[]): Promise<void> {
    const seq = ++this.#packSeq;
    const opens = this.#opens;
    const paths = packsHolding(o, index, own).map((p) => p.path);
    const uses = paths.length ? await this.api.packs(paths).catch(() => paths.map((path) => ({ path, why: 'Mistel could not read it' }))) : [];
    if (seq !== this.#packSeq || opens !== this.#opens) return;
    this.packUse = Object.fromEntries(uses.map((u) => [u.path, u.why]));
    const ok = uses.filter((u) => !u.why).map((u) => u.path);
    this.packs = this.packsTouched ? this.packs.filter((p) => ok.includes(p)) : ok;
  }

  /** Starts a new pack, with files already picked where there are. */
  startPack(paths: string[], own: KeyRow[], author: string): void {
    this.#reset();
    this.creating = true;
    this.authors = author;
    this.keys = defaultKeys(own, null);
    this.addFiles(paths);
  }

  addFiles(paths: string[]): void {
    for (const p of paths) {
      if (this.files.some((f) => f.from.path === p && !f.from.inPack)) continue;
      const path = packPath(p, this.files.map((f) => f.path));
      this.files.push({ path, from: { path: p, inPack: null }, name: path, version: null, id: null, status: 'ok' });
    }
    this.changed(0);
  }

  removeFile(path: string): void {
    this.files = this.files.filter((f) => f.path !== path);
    this.changed(0);
  }

  #takeInFile({ file, inPack }: TakeInFile): void {
    const row = inPack ? this.files.find((f) => f.path === inPack) : undefined;
    if (row) this.takeIn(row.path, { path: file, inPack: null }, null);
    else this.addFiles([file]);
  }

  /** Puts a newer copy from the library in place of a pack's file. */
  takeIn(path: string, from: Source, version: string | null): void {
    const f = this.files.find((x) => x.path === path);
    if (!f) return;
    f.from = from;
    f.version = version;
    f.status = 'ok';
    this.changed(0);
  }

  setPrevious(source: Source | null, own: KeyRow[]): void {
    this.previous = source;
    this.renamed = [];
    this.fixed = [];
    if (!this.keysTouched) this.keys = defaultKeys(own, this.choices.find((c) => this.#is(c.source))?.keyIds ?? null);
    this.changed(0);
  }

  /** A choice of the player's that changes the release: worked out again once typing pauses. */
  changed(wait = WAIT): void {
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => void this.refresh(), wait);
  }

  flipKey(id: string, on: boolean): void {
    this.keysTouched = true;
    this.keys = on ? [...new Set([...this.keys, id])] : this.keys.filter((k) => k !== id);
    this.changed(0);
  }

  flipPack(path: string, on: boolean): void {
    if (on && this.packUse[path]) return;
    this.packsTouched = true;
    this.packs = on ? [...new Set([...this.packs, path])] : this.packs.filter((p) => p !== path);
  }

  markRenamed(removed: string, added: string): void {
    this.renamed = [...this.renamed.filter(([a]) => a !== removed), [removed, added]];
    this.changed(0);
  }

  unmarkRenamed(added: string): void {
    this.renamed = this.renamed.filter(([, b]) => b !== added);
    this.changed(0);
  }

  markFixed(id: string, on: boolean): void {
    this.fixed = on ? [...new Set([...this.fixed, id])] : this.fixed.filter((x) => x !== id);
    this.changed(0);
  }

  /** Works out the release now. A newer request wins over an older one still on its way. */
  async refresh(): Promise<void> {
    clearTimeout(this.#timer);
    if (!this.active) return;
    const seq = ++this.#seq;
    try {
      const p = await this.api.preview(this.draft);
      if (seq !== this.#seq) return;
      this.preview = p;
      this.error = null;
    } catch (e) {
      if (seq !== this.#seq) return;
      this.error = message(e);
    }
  }

  /** Whether the release can be written now. */
  get ready(): boolean {
    return this.active && !this.busy && !!this.preview && this.preview.problems === 0 && !this.error;
  }

  /**
   * Signs and writes the release (with `folder`, a copy there too). Where a file is in the way, `replace` is asked;
   * the release goes on only on a yes. Returns what was written, or null.
   */
  async release(folder: string | null, replace: (path: string, version: string | null) => Promise<boolean>): Promise<Written | null> {
    if (this.busy) return null;
    await this.refresh();
    if (!this.ready) return null;
    this.busy = 'write';
    try {
      const d = this.draft;
      let r: Outcome = await this.api.write(d, folder, false);
      if (r.outcome === 'exists') {
        if (!(await replace(r.path, r.version))) return null;
        r = await this.api.write(d, folder, true);
      }
      if (r.outcome !== 'written') return null;
      const w: Written = r;
      this.result = w;
      const more = w.packs.length ? `, and ${w.packs.map(([p, v]) => `${p.split(/[\\/]/).pop()} v${v}`).join(', ')}` : '';
      toasts.show(`Released v${w.version}${w.signedBy.length ? `, signed by ${w.signedBy.join(' and ')}` : ''}${more}`, 'ok');
      for (const e of w.packErrors) toasts.show(`Not in the pack: ${e}`, 'warn');
      if (w.copyError) toasts.show(`Released over the file, but the copy was not written: ${w.copyError}`, 'warn');
      return w;
    } catch (e) {
      toasts.show(`Not released: ${message(e)}`, 'bad');
      return null;
    } finally {
      this.busy = null;
    }
  }

  /** After a release: open what was written again, so that the screen shows the next version to make. */
  async reopen(w: Written, own: KeyRow[], index: Index | null): Promise<void> {
    const result = w;
    await this.open(w.path, own, index);
    this.result = result;
  }

  close(): void {
    this.#reset();
  }
}

export const release = new ReleaseStore();
