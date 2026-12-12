<script lang="ts">
  import Button from './Button.svelte';
  import type { Problem } from '$lib/studio/types';

  /**
   * A problem in place: what happened in plain words, what to do, the buttons that do it, and the core's own text
   * folded away for a bug report. Ochre lets the work go on, vermilion stops the step.
   */
  let {
    problem,
    onaction,
    ondismiss,
  }: { problem: Problem; onaction?: (id: string) => void; ondismiss?: () => void } = $props();
</script>

<div class="prob" class:warn={problem.severity === 'warn'} role={problem.severity === 'warn' ? 'status' : 'alert'}>
  <i class="sq {problem.severity === 'warn' ? 'warn' : 'bad'}"></i>
  <div class="body">
    <b>{problem.title}</b>
    <span class="fix">{problem.fix}</span>
    {#if problem.actions.length || ondismiss}
      <div class="btns">
        {#each problem.actions as a, i (a.id)}
          <Button variant={i === 0 ? 'pri' : 'plain'} class="sm" onclick={() => onaction?.(a.id)}>{a.label}</Button>
        {/each}
        {#if ondismiss}<Button class="sm" onclick={ondismiss}>Dismiss</Button>{/if}
      </div>
    {/if}
    <details>
      <summary>Details for a bug report</summary>
      <code class="selectable">{problem.code}: {problem.detail}</code>
    </details>
  </div>
</div>

<style>
  .prob { display: grid; grid-template-columns: 9px minmax(0, 1fr); gap: 10px; padding: 12px 14px; border: 1px solid var(--badline); background: var(--badbg); border-radius: var(--radius); }
  .prob.warn { border-color: var(--warnline); background: var(--warnbg); }
  .sq { margin-top: 6px; }
  .body { display: flex; flex-direction: column; }
  b { color: var(--ink); font-weight: 700; }
  .fix { color: var(--ink2); font-size: 13px; margin-top: 2px; }
  .btns { display: flex; flex-wrap: wrap; gap: 8px; margin-top: 8px; }
  .btns :global(.sm) { height: 26px; padding: 0 9px; font-size: 13px; }
  details { margin-top: 8px; font-size: 12px; color: var(--ink3); }
  summary { cursor: pointer; }
  code { display: block; margin-top: 4px; font: 12px/1.6 var(--monof); color: var(--ink2); white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
