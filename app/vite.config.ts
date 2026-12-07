/// <reference types="vitest/config" />
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

// Tauri expects a fixed port and the built page in ui/dist.
export default defineConfig({
  root: 'ui',
  plugins: [svelte({ configFile: here('./svelte.config.js') })],
  resolve: {
    alias: {
      $lib: here('./ui/src/lib'),
      // `// @vitest-environment svelte-client`: a test file that runs Svelte's browser build
      'vitest-environment-svelte-client': here('./ui/src/client-env.ts'),
    },
  },
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { outDir: 'dist', emptyOutDir: true, target: 'es2022' },
  test: { root: '.', include: ['ui/src/**/*.test.ts'] },
});
