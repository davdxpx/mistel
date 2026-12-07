<script lang="ts" generics="T extends string">
  /** A choice from a short list, drawn like a field. */
  interface Props {
    label?: string;
    /** The name a screen reader says where the select has no label of its own above it. */
    ariaLabel?: string;
    value: T;
    options: { value: T; label: string }[];
    disabled?: boolean;
  }

  let { label, ariaLabel, value = $bindable(), options, disabled = false }: Props = $props();
</script>

{#snippet control()}
  <select class="fld sel" bind:value {disabled} aria-label={label ? undefined : (ariaLabel ?? 'Choose')}>
    {#each options as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
  </select>
{/snippet}

{#if label}<label class="f">{label}{@render control()}</label>{:else}{@render control()}{/if}

<style>
  .sel { appearance: none; padding-right: 30px; cursor: pointer; background: var(--paper) url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='16' height='16'%3E%3Cpath d='M4.5 6.5 8 10l3.5-3.5' fill='none' stroke='%234A5043' stroke-width='1.4' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E") no-repeat right 8px center; }
  .sel:disabled { opacity: 0.5; cursor: default; }
</style>
