import { defineConfig } from 'vite';

// The page is loaded from Tauri's own protocol: relative paths, no dev server needed.
export default defineConfig({
  base: './',
  build: { target: 'es2022', outDir: 'dist', emptyOutDir: true, sourcemap: false },
});
