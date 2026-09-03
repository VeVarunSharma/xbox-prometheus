import { defineConfig } from "vite";

export default defineConfig({
  build: {
    emptyOutDir: true,
    lib: {
      entry: "src/preload/index.ts",
      formats: ["cjs"],
      fileName: () => "index.cjs",
    },
    outDir: "dist/preload",
    rollupOptions: {
      external: ["electron"],
    },
    sourcemap: true,
    target: "node22",
  },
});
