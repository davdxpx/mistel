import { commands } from '../commands.svelte';
import { workspace } from '../workspace.svelte';
import { studio } from './store.svelte';
import type { StudioSubView } from './types';

function openSubView(view: StudioSubView): void {
  studio.subView = view;
  workspace.go('studio');
}

/** Registers command palette shortcuts for the universal Studio workspace. */
export function registerStudioCommands(): void {
  commands.add(
    { id: 'studio.init', label: 'Kit Studio: Initialize or open project', run: () => openSubView('init') },
    { id: 'studio.content', label: 'Kit Studio: Content recipes (MSBT / BYML)', run: () => openSubView('content') },
    { id: 'studio.display', label: 'Kit Studio: Native Screen Fill', run: () => openSubView('display') },
    { id: 'studio.lab', label: 'Kit Studio: Device lab and smoke', run: () => openSubView('lab') },
    { id: 'studio.export', label: 'Kit Studio: Export, sign, verify, and diff', run: () => openSubView('export') },
  );
}
