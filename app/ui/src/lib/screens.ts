import type { IconName } from './icons';

/** The places of the app: one per sidebar entry. Their views are wired in App.svelte. */
export type ScreenId =
  | 'library'
  | 'packs'
  | 'editor'
  | 'convert'
  | 'port'
  | 'release'
  | 'test'
  | 'studio'
  | 'muninn'
  | 'settings'
  | 'gallery';

export interface Screen {
  id: ScreenId;
  label: string;
  icon: IconName;
  /** Sidebar group; screens without one sit at the foot of the sidebar. */
  group?: string;
  /** Shown in development builds only. */
  dev?: boolean;
}

export const SCREENS: Screen[] = [
  { id: 'library', label: 'Library', icon: 'lib', group: 'Your games' },
  { id: 'packs', label: 'Packs', icon: 'pack', group: 'Your games' },
  { id: 'studio', label: 'Kit Studio', icon: 'grid', group: 'Make kits' },
  { id: 'editor', label: 'Editor', icon: 'edit', group: 'Make cheats' },
  { id: 'convert', label: 'Import and convert', icon: 'conv', group: 'Make cheats' },
  { id: 'port', label: 'Port', icon: 'port', group: 'Make cheats' },
  { id: 'release', label: 'Release and sign', icon: 'rel', group: 'Make cheats' },
  { id: 'test', label: 'Test on a device', icon: 'test', group: 'Make cheats' },
  { id: 'muninn', label: 'Muninn', icon: 'find', group: 'Find' },
  { id: 'gallery', label: 'Components', icon: 'grid', dev: true },
  { id: 'settings', label: 'Settings', icon: 'set' },
];

export const screens: Screen[] = SCREENS.filter((s) => !s.dev || import.meta.env.DEV);

export function screen(id: ScreenId): Screen {
  return SCREENS.find((s) => s.id === id)!;
}

export function isScreenId(v: unknown): v is ScreenId {
  return screens.some((s) => s.id === v);
}
