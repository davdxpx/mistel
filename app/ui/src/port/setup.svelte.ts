import { library } from '$lib/library/store.svelte';
import {
  blockers,
  choiceKey,
  fileChoices,
  pickFrom,
  pickTo,
  sameBuild,
  versionNamed,
  versionsFor,
  type FileChoice,
  type Version,
} from '$lib/port/model';
import type { Inputs } from '$lib/port/store.svelte';
import type { Backend, MainFacts } from '$lib/port/types';

/** What a port is set up with: the cheat file, the version it has and the one it goes to, and their mains. */
export class Setup {
  /** Files picked outside the library this session. */
  picked = $state<FileChoice[]>([]);
  fileKey = $state<string | null>(null);
  /** Build IDs of the version to port from and to. */
  from = $state<string | null>(null);
  to = $state<string | null>(null);
  /** Mains the player picked by hand, by the build ID of their version. */
  mains = $state<Record<string, MainFacts>>({});
  /** Versions only a picked main names. */
  extra = $state<Version[]>([]);
  /** The version name of the new build, where the file does not have it. */
  version = $state('');
  /** Why the last pick did not take. */
  note = $state<string | null>(null);

  #api: Backend;
  #index: () => typeof library.index;

  constructor(api: Backend, index: () => typeof library.index = () => library.index) {
    this.#api = api;
    this.#index = index;
  }

  get files(): FileChoice[] {
    const lib = fileChoices(this.#index());
    return [...lib, ...this.picked.filter((p) => !lib.some((f) => f.key === p.key))];
  }

  get file(): FileChoice | null {
    return this.files.find((f) => f.key === this.fileKey) ?? null;
  }

  get versions(): Version[] {
    const f = this.file;
    if (!f) return [];
    const vs = versionsFor(this.#index(), f.gameId, f.builds);
    return [...vs, ...this.extra.filter((x) => !vs.some((v) => sameBuild(v.buildId, x.buildId)))];
  }

  get fromVersion(): Version | null {
    return this.versions.find((v) => v.buildId === this.from) ?? null;
  }

  get toVersion(): Version | null {
    return this.versions.find((v) => v.buildId === this.to) ?? null;
  }

  /** The main a side reads: picked by hand, or the one in the dump of that version. */
  mainOf(v: Version | null): { path: string; buildId: string | null } | null {
    if (!v) return null;
    const m = this.mains[v.buildId];
    if (m) return { path: m.path, buildId: m.buildId };
    return v.dump ? { path: v.dump, buildId: v.buildId } : null;
  }

  get problems(): string[] {
    const [from, to] = [this.fromVersion, this.toVersion];
    return blockers({ file: this.file, from, fromMain: this.mainOf(from), to, toMain: this.mainOf(to) });
  }

  /** The word the new version goes by: the file's build key, the name given, or its label. */
  get toWord(): string {
    const v = this.toVersion;
    if (!v) return '';
    return v.inFile ?? (this.version.trim() || v.label);
  }

  /** Picks a file and the versions that fit it: to the newest dump the file has no build for, unless `to` says. */
  choose(key: string | null, to?: string | null, from?: string | null): void {
    this.fileKey = key;
    this.note = null;
    const vs = this.versions;
    const t = to ? versionNamed(vs, to) : pickTo(vs);
    const f = (from && vs.find((v) => v.inFile === from)) || pickFrom(vs, t);
    this.to = t?.buildId ?? null;
    this.from = f?.buildId ?? null;
    this.version = t && !t.inFile && t.named ? t.label : '';
  }

  pickTo(buildId: string | null): void {
    this.to = buildId;
    const t = this.toVersion;
    this.version = t && !t.inFile && t.named ? t.label : '';
    if (t && this.from && sameBuild(this.from, t.buildId)) this.from = pickFrom(this.versions, t)?.buildId ?? null;
  }

  /** A cheat file outside the library, picked by hand. */
  async addFile(path: string): Promise<void> {
    const facts = await this.#api.file({ path, inPack: null });
    const c: FileChoice = {
      key: choiceKey(path, null),
      path,
      inPack: null,
      label: `${facts.file}, outside the library`,
      gameId: facts.gameId,
      gameName: facts.gameName,
      builds: facts.builds,
    };
    if (!this.files.some((f) => f.key === c.key)) this.picked.push(c);
    this.choose(c.key);
  }

  /** A main picked by hand for one side: it takes the version its build ID names, or is a version of its own. */
  async addMain(side: 'from' | 'to', path: string): Promise<void> {
    this.note = null;
    const m = await this.#api.main(path);
    if (!m.buildId) {
      this.note = `${m.path} has no build ID: pick the main module of a dump`;
      return;
    }
    let v = this.versions.find((x) => sameBuild(x.buildId, m.buildId!));
    if (side === 'from' && !v?.inFile) {
      this.note = `The file has no build for that main (build ${m.buildId.slice(0, 8)})`;
      return;
    }
    if (!v) {
      v = { buildId: m.buildId, label: m.buildId.slice(0, 8), named: false, dump: null, inFile: null };
      this.extra.push(v);
    }
    this.mains[v.buildId] = m;
    if (side === 'from') this.from = v.buildId;
    else this.pickTo(v.buildId);
  }

  /** The file a tab or the Library names: from the library, or read where it is not in it. */
  async load(path: string, inPack: string | null, to: string, from?: string | null): Promise<void> {
    const key = choiceKey(path, inPack);
    if (!this.files.some((f) => f.key === key)) {
      const facts = await this.#api.file({ path, inPack });
      const label = inPack ? `${inPack.split('/').pop()} in ${path.split(/[\\/]/).pop()}` : facts.file;
      const shown = `${label}, outside the library`;
      this.picked.push({ key, path, inPack, label: shown, gameId: facts.gameId, gameName: facts.gameName, builds: facts.builds });
    }
    this.choose(key, to, from);
  }

  /** What a run reads, once nothing blocks it. */
  inputs(): Inputs | null {
    const f = this.file;
    const [from, to] = [this.fromVersion, this.toVersion];
    const [old, neu] = [this.mainOf(from), this.mainOf(to)];
    if (!f || !from || !to || !old || !neu || this.problems.length) return null;
    return {
      source: { path: f.path, inPack: f.inPack },
      old: old.path,
      new: neu.path,
      from: from.inFile,
      version: to.inFile ? null : this.version.trim() || null,
    };
  }
}
