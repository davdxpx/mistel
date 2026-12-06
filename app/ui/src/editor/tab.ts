import { commands } from '$lib/commands.svelte';
import { inTauri } from '$lib/status.svelte';
import type { Tab, TabType } from '$lib/tabs/types';
import { toasts } from '$lib/toasts.svelte';
import { workspace } from '$lib/workspace.svelte';
import { activeDoc, docFor, forget } from './docs.svelte';
import Editor from './Editor.svelte';
import SavedAside from './SavedAside.svelte';

function fileName(path: string): string {
  return path.split(/[\\/]/).pop() || path;
}

/** Opens cheat files, one tab each; a file already open comes to the front. */
export function openPaths(paths: string[]): void {
  for (const p of paths) workspace.open('mncf', p, fileName(p), { path: p });
}

/** Asks for cheat files and opens them. */
export async function openFiles(): Promise<void> {
  if (!inTauri) {
    toasts.show('Opening files needs the Mistel window', 'warn');
    return;
  }
  const { open } = await import('@tauri-apps/plugin-dialog');
  const picked = await open({ multiple: true, title: 'Open cheat files', filters: [{ name: 'Cheat files', extensions: ['mncf'] }] });
  if (picked) openPaths(Array.isArray(picked) ? picked : [picked]);
}

/** Save, Don't save or Cancel, for a file with changes. */
async function askUnsaved(title: string): Promise<'save' | 'drop' | 'cancel'> {
  const text = `${title} has changes that are not saved.`;
  if (!inTauri) return confirm(`${text} Close it without saving?`) ? 'drop' : 'cancel';
  const { message } = await import('@tauri-apps/plugin-dialog');
  const r = await message(text, { title: 'Unsaved changes', kind: 'warning', buttons: { yes: 'Save', no: "Don't save", cancel: 'Cancel' } });
  return r === 'Save' || r === 'Yes' ? 'save' : r === "Don't save" || r === 'No' ? 'drop' : 'cancel';
}

async function beforeClose(tab: Tab<'mncf'>): Promise<boolean> {
  const d = docFor(tab);
  await d.ready;
  if (d.dirty) {
    const answer = await askUnsaved(tab.title);
    if (answer === 'cancel') return false;
    if (answer === 'save' && !(await d.save())) return false;
    if (answer === 'drop') d.discard();
  }
  forget(tab.id);
  return true;
}

export const editorTab: TabType<'mncf'> = {
  kind: 'mncf',
  label: 'Cheat file',
  icon: 'file',
  screen: 'editor',
  view: Editor,
  aside: SavedAside,
  beforeClose,
};

/** Open, save and add a cheat, from the keys and the command palette. */
export function registerEditorCommands(): void {
  commands.add(
    { id: 'editor.open', label: 'Open cheat files', keys: 'Ctrl O', run: () => void openFiles() },
    {
      id: 'editor.save', label: 'Save cheat file', keys: 'Ctrl S', when: () => activeDoc()?.status === 'ready',
      run: () => {
        const d = activeDoc();
        if (d) void d.save().then((ok) => ok && toasts.show('Saved', 'ok'));
      },
    },
    {
      id: 'editor.addCheat', label: 'Add cheat', keys: 'Ctrl N', when: () => !!activeDoc()?.model && !activeDoc()?.error,
      run: () => {
        const d = activeDoc();
        if (!d) return;
        d.view = 'form';
        void d.edit({ op: 'addCheat', group: d.model?.cheats[d.sel]?.group ?? null });
      },
    },
  );
}
