import { editorTab } from '../../editor/tab';
import TabFrame from '../../screens/TabFrame.svelte';
import { registerTabType } from './registry';

/** The kinds of tab the app knows today. Their areas swap TabFrame for their own views. */
export function registerBuiltinTabTypes(): void {
  registerTabType(editorTab);
  registerTabType({ kind: 'pack', label: 'Pack', icon: 'pack', screen: 'packs', view: TabFrame });
  registerTabType({ kind: 'port', label: 'Port run', icon: 'port', screen: 'port', view: TabFrame });
}
