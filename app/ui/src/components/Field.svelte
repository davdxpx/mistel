<script lang="ts">
  import type { HTMLInputAttributes } from 'svelte/elements';

  /** A text field, with its label above it when it has one. */
  interface Props extends Omit<HTMLInputAttributes, 'value'> {
    label?: string;
    value?: string;
    mono?: boolean;
  }

  let { label, value = $bindable(''), mono = false, class: cls = '', ...rest }: Props = $props();
</script>

{#if label}
  <label class="f">{label}<input class="fld {cls}" class:mono bind:value {...rest} /></label>
{:else}
  <input class="fld {cls}" class:mono bind:value {...rest} />
{/if}
