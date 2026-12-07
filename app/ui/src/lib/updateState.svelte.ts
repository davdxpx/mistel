import type { UpdateState } from './updates';

/** What the last look for a newer Mistel found, and when: the quiet one at start or one the player asked for. */
export const lastUpdate = $state({
  found: null as UpdateState | null,
  at: null as number | null,
  error: null as string | null,
  looking: false,
});
