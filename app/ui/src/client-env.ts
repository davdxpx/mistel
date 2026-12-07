import type { Environment } from 'vitest/runtime';

/**
 * Runs a test file with Svelte's browser build, in Node. There `$state` keeps a proxy of an object, as in the app; the
 * default build for tests keeps the object itself, so a check that compares the two passes there and fails in the app.
 */
export default {
  name: 'svelte-client',
  viteEnvironment: 'client',
  setup: () => ({ teardown() {} }),
} satisfies Environment;
