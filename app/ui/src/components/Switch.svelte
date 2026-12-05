<script lang="ts">
  /** On or off for something that acts at once (a cheat on the device). The knob slides. */
  let { on = $bindable(false), label, disabled = false }: { on?: boolean; label: string; disabled?: boolean } = $props();
</script>

<button type="button" role="switch" class="sw" class:on aria-checked={on} aria-label={label} {disabled} onclick={() => (on = !on)}><i></i></button>

<style>
  .sw { width: 36px; height: 20px; border-radius: 10px; border: 0; padding: 2px; cursor: pointer; flex-shrink: 0; background: var(--sw-off); transition: background-color var(--t-mid) var(--ease); }
  .sw.on { background: var(--cell-ok); }
  .sw:disabled { opacity: 0.5; cursor: default; }
  i { width: 16px; height: 16px; border-radius: 50%; background: #ffffff; display: block; transition: transform var(--t-mid) var(--ease); }
  .on i { transform: translateX(16px); }
</style>
