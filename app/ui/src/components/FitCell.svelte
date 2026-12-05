<script lang="ts" module>
  /** Whether a cheat fits one game version: the four states of the fit grid. */
  export type Fit = 'ok' | 'warn' | 'bad' | 'off';
  export const FIT_WORDS: Record<Fit, string> = {
    ok: 'Fits',
    warn: 'Needs a port',
    bad: 'Stays off',
    off: 'Not in this version',
  };
</script>

<script lang="ts">
  /** One square is one cheat in one game version. A change of state fades the colour. */
  let { fit, size = 8, label }: { fit: Fit; size?: number; label?: string } = $props();
</script>

<i class="cell {fit}" style="width:{size}px;height:{size}px" title={label ?? FIT_WORDS[fit]}></i>

<style>
  .cell { display: block; flex-shrink: 0; transition: background-color var(--t-mid) var(--ease), transform var(--t-fast) var(--ease); }
  .cell:hover { transform: scale(1.35); }
  .ok { background: var(--cell-ok); }
  .warn { background: var(--cell-warn); }
  .bad { background: var(--cell-bad); }
  .off { background: var(--cell-off); }
</style>
