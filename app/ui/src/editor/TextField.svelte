<script lang="ts">
  import Field from '../components/Field.svelte';

  /**
   * A form field that sends each change on and takes the file's value back, except while it has the focus: the
   * text being typed is never overwritten by an answer for an older keystroke.
   */
  interface Props {
    label: string;
    value: string | null;
    onedit: (value: string) => void;
    mono?: boolean;
    placeholder?: string;
    /** Why the typed text cannot be used yet; shown under the field. */
    invalid?: (value: string) => string | null;
  }

  let { label, value, onedit, mono = false, placeholder, invalid }: Props = $props();
  let local = $state('');
  let focused = $state(false);
  const why = $derived(invalid?.(local) ?? null);

  $effect.pre(() => {
    const v = value ?? '';
    if (!focused) local = v;
  });
</script>

<div class="tf">
  <Field
    {label}
    {mono}
    {placeholder}
    bind:value={local}
    aria-invalid={why ? true : undefined}
    onfocus={() => (focused = true)}
    onblur={() => { focused = false; local = value ?? ''; }}
    oninput={() => { if (!invalid?.(local)) onedit(local); }}
  />
  {#if why}<span class="why">{why}</span>{/if}
</div>

<style>
  .tf { display: flex; flex-direction: column; gap: 4px; }
  .why { font-size: 13px; color: var(--bad); }
</style>
