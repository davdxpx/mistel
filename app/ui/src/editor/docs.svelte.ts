import { dumpFolders } from '$lib/folders.svelte';
import type { Tab } from '$lib/tabs/types';
import { toasts } from '$lib/toasts.svelte';
import { workspace } from '$lib/workspace.svelte';
import { tauriBackend } from './api';
import { Doc } from './doc.svelte';

/** The open files, by tab id. A tab's file is read when its view first shows, or when it is asked to close. */
const docs = new Map<string, Doc>();

export function docFor(tab: Tab<'mncf'>): Doc {
  let d = docs.get(tab.id);
  if (!d) {
    d = new Doc(tab.data.path, tauriBackend, {
      onDirty: (dirty) => workspace.setDirty(tab.id, dirty),
      onError: (m) => toasts.show(m, 'bad'),
      onReformat: () => toasts.show('The form wrote this file in the library layout: comments and hand spacing are gone.', 'warn'),
      drafts: typeof localStorage === 'undefined' ? null : localStorage,
      dumps: dumpFolders,
    });
    docs.set(tab.id, d);
  }
  return d;
}

/** The file of the tab in front, where that is a cheat file whose view has shown. */
export function activeDoc(): Doc | undefined {
  const t = workspace.activeTab;
  return t?.kind === 'mncf' ? docs.get(t.id) : undefined;
}

export function forget(tabId: string): void {
  docs.delete(tabId);
}

/** Reads a file again in every tab that has it open and nothing unsaved: after a release wrote it. */
export function reloadPath(path: string): void {
  for (const d of docs.values()) if (d.path === path) void d.reload();
}
