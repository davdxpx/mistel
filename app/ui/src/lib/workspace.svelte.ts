import { isScreenId, type ScreenId } from './screens';
import { isTabKind, tabType } from './tabs/registry';
import type { Tab, TabData, TabKind } from './tabs/types';

/** Where the app is: the screen in the sidebar, and the open tabs with the one in front. */
export interface Saved {
  v: 1;
  screen: ScreenId;
  tabs: Tab[];
  active: string | null;
  closed: { tab: Tab; at: number }[];
}

export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const KEY = 'mistel.workspace';
/** How many closed tabs Ctrl Shift T can bring back. */
const REOPEN_LIMIT = 20;

export class Workspace {
  screen = $state<ScreenId>('library');
  tabs = $state<Tab[]>([]);
  /** The tab in front, or null while a screen is in front. */
  active = $state<string | null>(null);
  #closed: { tab: Tab; at: number }[] = [];
  #store: KeyValueStore | null;
  #ids = 0;

  constructor(store: KeyValueStore | null = null) {
    this.#store = store;
  }

  get activeTab(): Tab | undefined {
    return this.tabs.find((t) => t.id === this.active);
  }

  /** The sidebar place that is lit: the screen, or the screen of the tab in front. */
  get place(): ScreenId {
    const tab = this.activeTab;
    return tab ? (tabType(tab.kind)?.screen ?? this.screen) : this.screen;
  }

  get canReopen(): boolean {
    return this.#closed.length > 0;
  }

  go(screen: ScreenId): void {
    this.screen = screen;
    this.active = null;
    this.save();
  }

  /** Opens a tab and brings it to the front; the same kind and key goes to the tab already open. */
  open<K extends TabKind>(kind: K, key: string, title: string, data: TabData[K]): Tab<K> {
    let tab = this.tabs.find((t) => t.kind === kind && t.key === key) as Tab<K> | undefined;
    if (!tab) {
      this.tabs.push({ id: this.#newId(), kind, key, title, dirty: false, data } as Tab);
      tab = this.tabs[this.tabs.length - 1] as Tab<K>;
    }
    this.activate(tab.id);
    return tab;
  }

  activate(id: string): void {
    const tab = this.tabs.find((t) => t.id === id);
    if (!tab) return;
    this.active = id;
    this.screen = tabType(tab.kind)?.screen ?? this.screen;
    this.save();
  }

  /** Closes a tab after its kind agrees (unsaved changes). Returns whether it closed. */
  async close(id: string, force = false): Promise<boolean> {
    const tab = this.tabs.find((t) => t.id === id);
    if (!tab) return false;
    const ask = tabType(tab.kind)?.beforeClose;
    if (!force && ask && !(await ask(tab))) return false;
    const at = this.tabs.findIndex((t) => t.id === id);
    if (at < 0) return false;
    this.tabs.splice(at, 1);
    this.#closed.push({ tab: $state.snapshot(tab) as Tab, at });
    if (this.#closed.length > REOPEN_LIMIT) this.#closed.shift();
    if (this.active === id) {
      // The neighbour on the right takes the front, else the one on the left, else the screen.
      const next = this.tabs[at] ?? this.tabs[at - 1];
      this.active = next ? next.id : null;
      if (next) this.screen = tabType(next.kind)?.screen ?? this.screen;
    }
    this.save();
    return true;
  }

  /** Brings back the tab closed last, where it was. */
  reopen(): Tab | undefined {
    const last = this.#closed.pop();
    if (!last) return undefined;
    const open = this.tabs.find((t) => t.kind === last.tab.kind && t.key === last.tab.key);
    if (open) {
      this.activate(open.id);
      return open;
    }
    const tab = { ...last.tab, id: this.#newId() };
    this.tabs.splice(Math.min(last.at, this.tabs.length), 0, tab);
    this.activate(tab.id);
    return this.tabs.find((t) => t.id === tab.id);
  }

  /** Moves a tab to another place in the strip. */
  move(id: string, to: number): void {
    const from = this.tabs.findIndex((t) => t.id === id);
    if (from < 0) return;
    to = Math.max(0, Math.min(to, this.tabs.length - 1));
    if (from === to) return;
    const [tab] = this.tabs.splice(from, 1);
    this.tabs.splice(to, 0, tab);
    this.save();
  }

  /** Ctrl Tab and Ctrl Shift Tab: the next or previous tab in strip order, round. From a screen, the first or last. */
  cycle(step: 1 | -1): void {
    if (!this.tabs.length) return;
    const at = this.tabs.findIndex((t) => t.id === this.active);
    const n = this.tabs.length;
    const next = at < 0 ? (step > 0 ? 0 : n - 1) : (at + step + n) % n;
    this.activate(this.tabs[next].id);
  }

  setDirty(id: string, dirty: boolean): void {
    const tab = this.tabs.find((t) => t.id === id);
    if (tab && tab.dirty !== dirty) {
      tab.dirty = dirty;
      this.save();
    }
  }

  setTitle(id: string, title: string): void {
    const tab = this.tabs.find((t) => t.id === id);
    if (tab && tab.title !== title) {
      tab.title = title;
      this.save();
    }
  }

  save(): void {
    if (!this.#store) return;
    const saved: Saved = {
      v: 1,
      screen: this.screen,
      tabs: $state.snapshot(this.tabs) as Tab[],
      active: this.active,
      closed: this.#closed,
    };
    try {
      this.#store.setItem(KEY, JSON.stringify(saved));
    } catch {
      // A full or locked store loses the layout of this session, nothing else.
    }
  }

  /** Puts back what the last session left. Kinds that are no longer known and broken entries are left out. */
  restore(): void {
    let raw: unknown;
    try {
      raw = JSON.parse(this.#store?.getItem(KEY) ?? 'null');
    } catch {
      return;
    }
    if (!raw || typeof raw !== 'object' || (raw as Saved).v !== 1) return;
    const s = raw as Partial<Saved>;
    const tabs = (Array.isArray(s.tabs) ? s.tabs : []).filter(validTab);
    this.active = null;
    this.tabs = tabs.map((t) => {
      const id = this.#newId();
      if (t.id === s.active) this.active = id;
      return { ...t, id };
    });
    this.#closed = (Array.isArray(s.closed) ? s.closed : [])
      .filter((c) => c && validTab(c.tab) && Number.isInteger(c.at))
      .slice(-REOPEN_LIMIT);
    if (isScreenId(s.screen)) this.screen = s.screen;
    if (this.activeTab) this.screen = tabType(this.activeTab.kind)?.screen ?? this.screen;
  }

  #newId(): string {
    return `t${++this.#ids}`;
  }
}

function validTab(t: unknown): t is Tab {
  if (!t || typeof t !== 'object') return false;
  const v = t as Tab;
  return (
    isTabKind(v.kind) &&
    typeof v.id === 'string' &&
    typeof v.key === 'string' &&
    typeof v.title === 'string' &&
    typeof v.dirty === 'boolean' &&
    !!v.data &&
    typeof v.data === 'object'
  );
}

/** The one workspace of the window, saved in the webview's local storage. */
export const workspace = new Workspace(typeof localStorage === 'undefined' ? null : localStorage);
