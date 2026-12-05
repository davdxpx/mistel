<script lang="ts">
  import type { Snippet } from 'svelte';
  import { slide } from 'svelte/transition';
  import { MID, ease, ms } from '$lib/motion';
  import Icon from './Icon.svelte';

  /** One section of the inspector on the right: a heading, an optional note, the content. It can fold. */
  interface Props {
    title: string;
    meta?: string;
    collapsible?: boolean;
    open?: boolean;
    children: Snippet;
  }

  let { title, meta, collapsible = false, open = $bindable(true), children }: Props = $props();
  const id = $props.id();
</script>

<section class="sect">
  {#if collapsible}
    <button type="button" class="head fold" aria-expanded={open} aria-controls={id} onclick={() => (open = !open)}>
      <span class="chev" class:open><Icon name="chev" size={14} /></span>
      <span class="h3">{title}</span>
      {#if meta}<span class="meta push">{meta}</span>{/if}
    </button>
  {:else}
    <div class="head"><span class="h3">{title}</span>{#if meta}<span class="meta push">{meta}</span>{/if}</div>
  {/if}
  {#if open}
    <div {id} class="body" transition:slide={{ duration: ms(MID), easing: ease }}>{@render children()}</div>
  {/if}
</section>

<style>
  .head { display: flex; align-items: baseline; gap: 6px; }
  .fold { border: 0; background: none; padding: 0; cursor: pointer; text-align: left; align-items: center; width: 100%; }
  .chev { display: inline-flex; color: var(--ink3); transition: transform var(--t-mid) var(--ease); }
  .chev.open { transform: rotate(90deg); }
  .body { display: flex; flex-direction: column; gap: 10px; }
</style>
