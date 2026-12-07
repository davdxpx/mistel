/**
 * How the window looks, as the player set it in Settings, Look: the theme, how dense lists are, motion and the text
 * size. Kept in the window's local storage, so that it applies before the first frame of the next start.
 */

export type Theme = 'light' | 'contrast';
export type Density = 'comfortable' | 'compact';
export type Motion = 'system' | 'reduced';
export const SIZES = [90, 100, 110, 125] as const;
export type Size = (typeof SIZES)[number];

export interface Look {
  theme: Theme;
  density: Density;
  motion: Motion;
  size: Size;
}

export const DEFAULT_LOOK: Look = { theme: 'light', density: 'comfortable', motion: 'system', size: 100 };

const KEY = 'mistel.look';

type Storage = { getItem(k: string): string | null; setItem(k: string, v: string): void } | null;

/** The look a stored text gives; anything it does not say, or says wrongly, stays as the default. */
export function parseLook(text: string | null): Look {
  let raw: Record<string, unknown> = {};
  try {
    const v = JSON.parse(text ?? 'null');
    if (v && typeof v === 'object' && !Array.isArray(v)) raw = v;
  } catch {
    // a broken entry is the default look, never a window that does not start
  }
  const pick = <T>(v: unknown, ok: readonly T[], d: T): T => (ok.includes(v as T) ? (v as T) : d);
  return {
    theme: pick(raw.theme, ['light', 'contrast'] as const, DEFAULT_LOOK.theme),
    density: pick(raw.density, ['comfortable', 'compact'] as const, DEFAULT_LOOK.density),
    motion: pick(raw.motion, ['system', 'reduced'] as const, DEFAULT_LOOK.motion),
    size: pick(raw.size, SIZES, DEFAULT_LOOK.size),
  };
}

/** Puts the look on the root element: the token overrides in tokens.css key on these attributes. */
export function applyLook(l: Look, root: { dataset: DOMStringMap } | null = globalThis.document?.documentElement ?? null): void {
  if (!root) return;
  root.dataset.theme = l.theme;
  root.dataset.density = l.density;
  root.dataset.motion = l.motion;
}

class LookStore {
  current = $state<Look>({ ...DEFAULT_LOOK });
  #storage: Storage;
  #zoom: (factor: number) => Promise<void>;

  constructor(storage: Storage, zoom: (factor: number) => Promise<void>) {
    this.#storage = storage;
    this.#zoom = zoom;
    this.current = parseLook(storage?.getItem(KEY) ?? null);
  }

  /** Applies the stored look: at start, before the window mounts. */
  start(): void {
    applyLook(this.current);
    if (this.current.size !== 100) void this.#zoom(this.current.size / 100).catch(() => undefined);
  }

  set(change: Partial<Look>): void {
    const next = parseLook(JSON.stringify({ ...this.current, ...change }));
    const resized = next.size !== this.current.size;
    this.current = next;
    applyLook(next);
    this.#storage?.setItem(KEY, JSON.stringify(next));
    if (resized) void this.#zoom(next.size / 100).catch(() => undefined);
  }
}

async function webviewZoom(factor: number): Promise<void> {
  if (!(typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window)) return;
  const { getCurrentWebview } = await import('@tauri-apps/api/webview');
  await getCurrentWebview().setZoom(factor);
}

export { LookStore };
export const look = new LookStore(typeof localStorage === 'undefined' ? null : localStorage, webviewZoom);
