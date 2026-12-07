import { prefersReducedMotion } from 'svelte/motion';
import { cubicOut } from 'svelte/easing';
import { look } from './look.svelte';

/** The two durations of the app, in ms: quick feedback and calm moves. Both are 0 under reduced motion, the system's or
 * the one set in Settings, Look. */
export const FAST = 120;
export const MID = 200;

/** A duration that respects prefers-reduced-motion. */
export function ms(duration: number): number {
  return prefersReducedMotion.current || look.current.motion === 'reduced' ? 0 : duration;
}

/** Spring settings for things that slide into place (the nav marker, the segment marker). */
export const SLIDE = { stiffness: 0.2, damping: 0.85 } as const;

export const ease = cubicOut;
