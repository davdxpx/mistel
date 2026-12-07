<script lang="ts">
  import { slide } from 'svelte/transition';
  import Button from '../../components/Button.svelte';
  import { MID, ease, ms } from '$lib/motion';
  import { inTauri } from '$lib/status.svelte';
  import { toasts } from '$lib/toasts.svelte';

  /** A list of folders in a box: each with its path and a way to take it off, and a button to add one. */
  interface Props {
    title: string;
    about: string;
    paths: string[];
    /** Words beside a path, such as a place's name. */
    names?: string[];
    add: (path: string) => void | Promise<void>;
    remove: (at: number) => void | Promise<void>;
    empty?: string;
    /** One folder at most: the button changes it. */
    single?: boolean;
  }

  let { title, about, paths, names, add, remove, empty = 'None yet.', single = false }: Props = $props();

  async function pick() {
    if (!inTauri) return void toasts.show('Picking folders needs the Mistel window', 'warn');
    const { open } = await import('@tauri-apps/plugin-dialog');
    const picked = await open({ directory: true, multiple: false, title, defaultPath: paths[0] });
    if (typeof picked !== 'string') return;
    if (!single && paths.includes(picked)) return void toasts.show('That folder is on the list already', 'info');
    await add(picked);
  }
</script>

<div class="box">
  <div class="bh"><span class="h3">{title}</span><span class="meta push">{about}</span></div>
  {#each paths as p, i (p)}
    <div class="path" transition:slide={{ duration: ms(MID), easing: ease }}>
      {#if names?.[i]}<span class="name">{names[i]}</span>{/if}
      <span class="mono" title={p}>{p}</span>
      <button type="button" class="x" aria-label="Take {p} off" onclick={() => remove(i)}>{single ? 'Clear' : 'Remove'}</button>
    </div>
  {:else}
    <div class="path"><span class="note">{empty}</span></div>
  {/each}
  <div class="bf"><Button onclick={pick}>{single ? (paths.length ? 'Choose another folder' : 'Choose a folder') : 'Add a folder'}</Button></div>
</div>

<style>
  .box { border: 1px solid var(--rule); border-radius: var(--radius); }
  .bh { display: flex; align-items: baseline; gap: 12px; padding: 12px 14px; border-bottom: 1px solid var(--rule); }
  .path { display: flex; gap: 12px; align-items: center; padding: 9px 14px; border-bottom: 1px solid var(--rule); font-size: 14px; }
  .name { font-weight: 500; white-space: nowrap; }
  .mono { flex: 1; min-width: 0; font-size: 13px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .x { border: 0; background: none; color: var(--ink3); cursor: pointer; font-size: 13px; padding: 2px 4px; }
  .x:hover { color: var(--bad); }
  .bf { padding: 10px 14px; }
</style>
