import type { TabKind, TabType } from './types';

const types = new Map<string, TabType>();

/** Makes a kind of tab known. Call it once per kind, before the saved tabs are restored. */
export function registerTabType<K extends TabKind>(type: TabType<K>): void {
  if (types.has(type.kind)) throw new Error(`tab kind ${type.kind} is registered twice`);
  types.set(type.kind, type as unknown as TabType);
}

export function tabType<K extends TabKind>(kind: K): TabType<K> | undefined {
  return types.get(kind) as TabType<K> | undefined;
}

export function isTabKind(kind: unknown): kind is TabKind {
  return typeof kind === 'string' && types.has(kind);
}
