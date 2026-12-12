import { inTauri } from '$lib/status.svelte';
import { toasts } from '$lib/toasts.svelte';

/** The native file and folder dialogs Kit Studio uses; outside the Mistel window they explain themselves. */
async function dialog() {
  if (!inTauri) {
    toasts.show('File pickers need the Mistel window', 'warn');
    return null;
  }
  return import('@tauri-apps/plugin-dialog');
}

export async function pickFolder(title: string, defaultPath?: string): Promise<string | null> {
  const d = await dialog();
  const picked = await d?.open({ directory: true, multiple: false, title, defaultPath });
  return typeof picked === 'string' ? picked : null;
}

export async function pickFile(
  title: string,
  filters: { name: string; extensions: string[] }[],
  defaultPath?: string,
): Promise<string | null> {
  const d = await dialog();
  const picked = await d?.open({ multiple: false, title, filters, defaultPath });
  return typeof picked === 'string' ? picked : null;
}

export async function pickFiles(title: string, filters: { name: string; extensions: string[] }[]): Promise<string[]> {
  const d = await dialog();
  const picked = await d?.open({ multiple: true, title, filters });
  if (!picked) return [];
  return Array.isArray(picked) ? picked : [picked];
}

export async function pickSave(
  title: string,
  defaultPath: string,
  filters: { name: string; extensions: string[] }[],
): Promise<string | null> {
  const d = await dialog();
  const picked = await d?.save({ title, defaultPath, filters });
  return typeof picked === 'string' ? picked : null;
}
