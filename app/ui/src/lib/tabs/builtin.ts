import TabFrame from '../../screens/TabFrame.svelte';
import { registerTabType } from './registry';

/** The kinds of tab the app knows today. Their areas swap TabFrame for their own views. */
export function registerBuiltinTabTypes(): void {
  registerTabType({ kind: 'mncf', label: 'Cheat file', icon: 'file', screen: 'editor', view: TabFrame });
  registerTabType({ kind: 'pack', label: 'Pack', icon: 'pack', screen: 'packs', view: TabFrame });
  registerTabType({ kind: 'port', label: 'Port run', icon: 'port', screen: 'port', view: TabFrame });
}
