import { builtinModules } from "node:module";

import { defineConfig } from "vite";

const nodeBuiltins = [
  ...builtinModules,
  ...builtinModules.map((module) => `node:${module}`),
];

export default defineConfig({
  build: {
    emptyOutDir: true,
    lib: {
      entry: "src/main/index.ts",
      formats: ["cjs"],
      fileName: () => "index.cjs",
    },
    outDir: "dist/main",
    rollupOptions: {
      external: ["electron", "electron-updater", ...nodeBuiltins],
    },
    sourcemap: true,
    target: "node22",
  },
});
