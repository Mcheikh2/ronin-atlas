import { defineConfig } from "vite";

// `npm run dev` serves the UI on 47129 and forwards /api to `atlas serve` on 47120.
export default defineConfig({
  base: "./",
  server: {
    host: "127.0.0.1",
    port: 47129,
    strictPort: true,
    proxy: { "/api": "http://127.0.0.1:47120" },
  },
  build: {
    outDir: "dist",
    assetsInlineLimit: 0,
    chunkSizeWarningLimit: 900,
  },
});
