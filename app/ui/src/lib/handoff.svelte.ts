/**
 * What one screen hands to the next when it sends the player there: the Library opens Port with a game chosen, Packs
 * opens Release with a pack. The receiving screen takes its entry and sets it back to null.
 */
export const handoff = $state({
  port: null as { gameId: string; file: string; inPack: string | null; to: string } | null,
  release: null as { path: string } | null,
  test: null as { file: string; inPack: string | null } | null,
});
