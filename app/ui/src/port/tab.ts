import { commands } from '$lib/commands.svelte';
import { library } from '$lib/library/store.svelte';
import { tauriBackend } from '$lib/port/api';
import { canAccept, canLeave, shownVersion, tabKey, tabTitle, undecided, type Decisions } from '$lib/port/model';
import { Ports, type Ask, type Inputs, type PortRun } from '$lib/port/store.svelte';
import type { PortView, Written } from '$lib/port/types';
import { inTauri } from '$lib/status.svelte';
import type { Tab, TabType } from '$lib/tabs/types';
import { toasts } from '$lib/toasts.svelte';
import { workspace } from '$lib/workspace.svelte';
import { docFor, forget as forgetDoc } from '../editor/docs.svelte';
import RunView from './RunView.svelte';
import { Setup } from './setup.svelte';

/** The ports of the window, one per port tab, and the setup of the Port screen. */
export const ports = new Ports(tauriBackend);
export const setup = new Setup(tauriBackend);

export type PortTab = Tab<'port'>;

const leaf = (p: string) => p.split(/[\\/]/).pop() || p;
const samePath = (a: string, b: string) => (/^[a-z]:/i.test(a) ? a.toLowerCase() === b.toLowerCase() : a === b);

function tabOf(key: string): PortTab | undefined {
  return workspace.tabs.find((t) => t.kind === 'port' && t.key === key) as PortTab | undefined;
}

/** The run of a port tab; its decisions live in the tab, so that they come back with it on the next start. */
export function runOf(tab: PortTab): PortRun {
  const key = tab.key;
  return ports.of(key, tab.data.decisions ?? {}, (d: Decisions) => {
    const t = tabOf(key);
    if (!t) return;
    t.data.decisions = d;
    workspace.save();
  });
}

/** What a tab's run reads, where the tab knows all of it. */
export function inputsOf(tab: PortTab): Inputs | null {
  const d = tab.data;
  if (!d.old || !d.new) return null;
  return { source: { path: d.file, inPack: d.inPack ?? null }, old: d.old, new: d.new, from: d.from ?? null, version: d.version ?? null };
}

/** Opens the tab of a port (or brings it to the front with these inputs) and runs it. */
export function startPort(inputs: Inputs, to: string): PortTab {
  const { path, inPack } = inputs.source;
  const key = tabKey(path, inPack, to);
  const open = tabOf(key);
  // a port of the same file and version that runs keeps its mains; it can be stopped first
  if (open && ports.has(key) && runOf(open).busy) {
    workspace.activate(open.id);
    toasts.show('This port is running: stop it first to run it with other mains', 'warn');
    return open;
  }
  const data = { file: path, inPack, to, from: inputs.from, old: inputs.old, new: inputs.new, version: inputs.version };
  const tab = workspace.open('port', key, tabTitle(path, inPack, to), { ...data, decisions: {} });
  Object.assign(tab.data, data);
  workspace.setTitle(tab.id, tabTitle(path, inPack, to));
  workspace.save();
  void runOf(tab).start(inputs);
  return tab;
}

/** Runs the port the Port screen is set up for. */
export function startFromSetup(): boolean {
  const inputs = setup.inputs();
  if (!inputs) return false;
  startPort(inputs, setup.toWord);
  return true;
}

async function dialog() {
  return import('@tauri-apps/plugin-dialog');
}

/** The questions of a write, asked with the system's dialogs. */
export const ask: Ask = {
  async replace(path: string, v: PortView): Promise<'replace' | 'save-as' | 'cancel'> {
    const what = v.added ? `gets ${v.new.version}` : `gets the new places for ${v.new.version}`;
    const text =
      `${leaf(path)} ${what}: Mistel replaces the file with the ported one. Cheats you left out stay as they were. ` +
      'The file is written in the library layout, so comments and hand spacing are not kept.' +
      (v.signed ? ' Its signature does not hold for the new text: sign it again in Release.' : '');
    if (!inTauri) return confirm(`${text} Replace it?`) ? 'replace' : 'cancel';
    const { message } = await dialog();
    const r = await message(text, {
      title: v.added ? `Add ${v.new.version} to the file` : `Update ${v.new.version} in the file`,
      kind: 'warning',
      buttons: { yes: 'Replace', no: 'Save as new file', cancel: 'Cancel' },
    });
    return r === 'Replace' || r === 'Yes' ? 'replace' : r === 'Save as new file' || r === 'No' ? 'save-as' : 'cancel';
  },
  async saveAs(defaultPath: string): Promise<string | null> {
    if (!inTauri) return null;
    const { save } = await dialog();
    return save({ title: 'Save the ported file', defaultPath, filters: [{ name: 'Cheat files', extensions: ['mncf'] }] });
  },
  blocked(path: string): string | null {
    const t = workspace.tabs.find((x) => x.kind === 'mncf' && samePath(x.key, path));
    return t?.dirty ? `${t.title} has changes in the editor that are not saved: save or close them first` : null;
  },
};

/** After a write: an editor tab of that file reads it again, and the library sees the new version. */
function afterWrite(w: Written): void {
  const t = workspace.tabs.find((x) => x.kind === 'mncf' && samePath(x.key, w.path));
  if (t && !t.dirty) forgetDoc(t.id);
  if (library.index) void library.scan();
  toasts.show(`Wrote ${leaf(w.path)}: ${w.fit} of ${w.total} cheats fit ${shownVersion(w.version)}`, 'ok');
}

/** Writes a run's result after the player said where. */
export async function writeRun(run: PortRun): Promise<Written | null> {
  const w = await run.write(ask);
  if (w) afterWrite(w);
  else if (run.writeError) toasts.show(run.writeError, 'bad');
  return w;
}

/** Opens a cheat file in the editor at one cheat. */
export function openAt(path: string, index: number): void {
  const tab = workspace.open('mncf', path, leaf(path), { path });
  const d = docFor(tab);
  void d.ready.then(() => {
    d.view = 'form';
    d.select(index);
  });
}

/** Fix by hand: the result is written first (the editor works on the file), then the cheat opens in the editor. */
export async function fixCheat(run: PortRun, index: number): Promise<void> {
  if (run.phase === 'written' && run.written) return openAt(run.written.path, index);
  if (!run.decide(index, 'fix', false)) return;
  const w = await writeRun(run);
  if (w) openAt(w.path, index);
}

async function beforeClose(tab: PortTab): Promise<boolean> {
  const run = ports.has(tab.key) ? runOf(tab) : null;
  if (run?.unsaved && inTauri) {
    const { message } = await dialog();
    const r = await message(`${tab.title}: your decisions are not written to the file yet.`, {
      title: 'Close the port',
      kind: 'warning',
      buttons: { ok: 'Close without writing', cancel: 'Keep it open' },
    });
    if (r !== 'Close without writing' && r !== 'Ok') return false;
  }
  await ports.drop(tab.key).catch(() => {});
  return true;
}

export const portTab: TabType<'port'> = {
  kind: 'port',
  label: 'Port run',
  icon: 'port',
  screen: 'port',
  view: RunView,
  beforeClose,
};

/** The port in front, where a port tab is in front and its run is known. */
function front(): PortRun | null {
  const t = workspace.activeTab;
  return t?.kind === 'port' && ports.has(t.key) ? runOf(t as PortTab) : null;
}

/** Whether keys go to a field: then the single-letter keys of the list are the field's. */
function typing(): boolean {
  const el = typeof document === 'undefined' ? null : document.activeElement;
  return !!el && (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || el instanceof HTMLSelectElement || (el as HTMLElement).isContentEditable);
}

const ready = () => !typing() && front()?.phase === 'done';
const cur = () => front()?.current ?? null;

/** Port from the palette, and the keys of a port tab. */
export function registerPortCommands(): void {
  commands.add(
    { id: 'port.open', label: 'Port cheats to a new game version', run: () => workspace.go('port') },
    {
      id: 'port.run', label: 'Run the port', keys: 'Ctrl Enter',
      when: () => workspace.screen === 'port' && !workspace.active && setup.problems.length === 0,
      run: () => void startFromSetup(),
    },
    { id: 'port.stop', label: 'Stop the port', keys: 'Escape', when: () => front()?.phase === 'running', run: () => void front()?.stop() },
    {
      id: 'port.accept', label: 'Accept the cheat', keys: 'A', when: () => ready() && !!cur() && canAccept(cur()!),
      run: () => front()?.decide(front()!.sel, 'accept'),
    },
    {
      id: 'port.leave', label: 'Leave the cheat out', keys: 'L', when: () => ready() && !!cur() && (canLeave(cur()!) || !cur()!.good),
      run: () => front()?.decide(front()!.sel, 'leave'),
    },
    {
      id: 'port.fix', label: 'Fix the cheat by hand', keys: 'E', when: () => !typing() && !!cur() && (front()?.phase === 'done' || front()?.phase === 'written'),
      run: () => {
        const r = front();
        if (r) void fixCheat(r, r.sel);
      },
    },
    { id: 'port.next', label: 'Next cheat', keys: 'J', when: () => !typing() && !!front()?.view, run: () => front()?.move(1) },
    { id: 'port.prev', label: 'Previous cheat', keys: 'K', when: () => !typing() && !!front()?.view, run: () => front()?.move(-1) },
    {
      id: 'port.rest', label: 'Leave out the rest',
      when: () => front()?.phase === 'done' && undecided(front()!.view!, front()!.decisions).length > 0,
      run: () => front()?.leaveRest(),
    },
    {
      id: 'port.write', label: 'Write the ported file', keys: 'Ctrl S', when: () => front()?.phase === 'done',
      run: () => {
        const r = front();
        if (r) void writeRun(r);
      },
    },
  );
}
