import type { ScreenId } from './screens';

/**
 * What the status bar and the sidebar counts show. The shell starts with nothing known;
 * the areas that know (device, library, keys, core) fill it in.
 */
export const status = $state({
  device: null as string | null,
  dumps: null as string | null,
  signingKey: null as string | null,
  signingKeyId: null as string | null,
  activeEngine: 'peanuts',
  core: null as string | null,
  format: 'mncf/1',
  /** More words for the title bar while a screen shows: "lumen-drift.mncf, release v5". */
  detail: null as { screen: ScreenId; text: string } | null,
  /** Counts beside the sidebar entries: files with news, port runs waiting. */
  badges: {} as Partial<Record<ScreenId, number>>,
});

/** True inside the Tauri window, false in a plain browser (vite dev without the shell). */
export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
