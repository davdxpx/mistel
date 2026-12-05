<script lang="ts">
  /** A shortcut chip, as on the buttons: "Ctrl Enter". */
  let { keys }: { keys: string } = $props();
</script>

<span class="kbd">{keys}</span>
