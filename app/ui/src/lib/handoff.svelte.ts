/**
 * What one screen hands to the next when it sends the player there: the Library opens Port with a game chosen, Packs
 * opens Release with a pack. The receiving screen takes its entry and sets it back to null.
 */
export const handoff = $state({
  port: null as { gameId: string; file: string; inPack: string | null; to: string } | null,
  /**
   * A file or pack to release; with `takeIn`, a file (Port's result beside a pack) that goes into the pack in place of
   * the pack's file at `inPack`.
   */
  release: null as { path: string; takeIn?: { file: string; inPack: string | null } | null } | null,
  test: null as { file: string; inPack: string | null } | null,
});
