import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

const repoRoot = decodeURIComponent(new URL("../..", import.meta.url).pathname).replace(
  /^\/([a-zA-Z]:)/,
  "$1",
);

// Tauri expects a fixed dev port and no screen clearing.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  base: "./",
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
    fs: {
      // File-type badges live in the repo-root assets/icons/ set.
      allow: [repoRoot],
    },
  },
  build: {
    target: "es2022",
    outDir: "dist",
    emptyOutDir: true,
  },
});
