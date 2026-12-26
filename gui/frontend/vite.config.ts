import { resolve } from "node:path";
import { defineConfig } from "vite";
import solidPlugin from "vite-plugin-solid";

export default defineConfig({
  plugins: [solidPlugin()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  test: {
    environment: "node",
  },
  esbuild: {
    legalComments: "none",
  },
  build: {
    target: "es2022",
    minify: "esbuild",
    modulePreload: { polyfill: false },
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      input: {
        explorer: resolve(__dirname, "explorer.html"),
        "quick-progress": resolve(__dirname, "quick-progress.html"),
      },
    },
  },
});
