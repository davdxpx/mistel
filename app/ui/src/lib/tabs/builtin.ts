import { editorTab } from '../../editor/tab';
import { portTab } from '../../port/tab';
import TabFrame from '../../screens/TabFrame.svelte';
import { registerTabType } from './registry';

/** The kinds of tab the app knows today. Their areas swap TabFrame for their own views. */
export function registerBuiltinTabTypes(): void {
  registerTabType(editorTab);
  registerTabType({ kind: 'pack', label: 'Pack', icon: 'pack', screen: 'packs', view: TabFrame });
  registerTabType(portTab);
}
