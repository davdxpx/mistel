import type { Component } from 'svelte';
import type { IconName } from '../icons';
import type { ScreenId } from '../screens';

/**
 * What each kind of tab carries. An area adds its own kind by merging into this interface:
 *
 *   declare module '$lib/tabs/types' { interface TabData { 'muninn': { game: string } } }
 *
 * The data must be plain JSON: it is saved and restored on the next start.
 */
export interface TabData {
  /** One .mncf cheat file, opened in the editor. */
  mncf: { path: string };
  /** One .mncp pack. */
  pack: { path: string };
  /**
   * One port run: a cheat file (or a file in the pack `file`) moved to another game version. `to` names the version;
   * the mains, the version name and the player's decisions come once the port is set up.
   */
  port: {
    file: string;
    to: string;
    inPack?: string | null;
    from?: string | null;
    old?: string | null;
    new?: string | null;
    version?: string | null;
    decisions?: Record<string, 'accept' | 'leave' | 'fix'>;
  };
}

export type TabKind = keyof TabData;

export interface Tab<K extends TabKind = TabKind> {
  /** Unique for the life of the tab. */
  id: string;
  kind: K;
  /** What the tab shows (a path, a run): opening the same kind and key again goes to the open tab. */
  key: string;
  title: string;
  /** Changes not saved yet. */
  dirty: boolean;
  data: TabData[K];
}

/** One kind of tab: how it looks and which view shows it. */
export interface TabType<K extends TabKind = TabKind> {
  kind: K;
  /** What the thing is, in words: "Cheat file". */
  label: string;
  icon: IconName;
  /** The sidebar place that lights up while a tab of this kind is in front. */
  screen: ScreenId;
  view: Component<{ tab: Tab<K> }>;
  /** Drawn at the right end of the tab strip while a tab of this kind is in front (save state, a run's progress). */
  aside?: Component<{ tab: Tab<K> }>;
  /** Asked before the tab closes; false keeps it open. Without it, a tab closes at once. */
  beforeClose?: (tab: Tab<K>) => boolean | Promise<boolean>;
}
