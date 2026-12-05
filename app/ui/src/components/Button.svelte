<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { HTMLButtonAttributes } from 'svelte/elements';
  import type { IconName } from '$lib/icons';
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';

  /** Ink buttons are actions (pri); the plain one is a quiet choice; bad is for what cannot be taken back. */
  interface Props extends HTMLButtonAttributes {
    variant?: 'plain' | 'pri' | 'bad';
    /** The shortcut of this action, shown on the button. */
    keys?: string;
    icon?: IconName;
    children?: Snippet;
  }

  let { variant = 'plain', keys, icon, children, type = 'button', class: cls = '', ...rest }: Props = $props();
</script>

<button {type} class="btn {variant === 'plain' ? '' : variant} {cls}" {...rest}>
  {#if icon}<Icon name={icon} />{/if}
  {@render children?.()}
  {#if keys}<Kbd {keys} />{/if}
</button>
