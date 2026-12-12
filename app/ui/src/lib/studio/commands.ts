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
    { id: 'studio.init', label: 'Studio: Initialize project from dump', run: () => openSubView('init') },
    { id: 'studio.content', label: 'Studio: Content and display', run: () => openSubView('content') },
    { id: 'studio.lab', label: 'Studio: Device lab and smoke', run: () => openSubView('lab') },
    { id: 'studio.export', label: 'Studio: Export and diff', run: () => openSubView('export') },
    { id: 'studio.verify', label: 'Studio: Verify artifact', run: () => openSubView('verify') },
  );
}
