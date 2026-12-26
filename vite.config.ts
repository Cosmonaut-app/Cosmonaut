import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig(async () => ({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(import.meta.dirname, "./src"),
    },
  },
  build: {
    rollupOptions: {
      output: {
        manualChunks(id: string | string[]) {
          if (id.includes("node_modules/monaco-editor")) {
            return "monaco-editor";
          }
        },
      },
    },
  },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["./src/test/setup.ts"],
    // src-tauri contains the Rust suite; vitest must not walk into it.
    exclude: ["node_modules/**", "src-tauri/**", "dist/**"],
    coverage: {
      provider: "v8",
      reporter: ["text", "json-summary", "html", "lcov"],
      include: [
        "src/stores/**/*.{ts,tsx}",
        "src/lib/**/*.{ts,tsx}",
        "src/hooks/**/*.{ts,tsx}",
        "src/components/**/*.{ts,tsx}",
      ],
      exclude: [
        // Editor theming is Monaco configuration data with no branching logic.
        "src/lib/monacoTheme.ts",
        // shadcn/ui primitives are vendored upstream code, not ours to test.
        "src/components/ui/**",
        // Thin invoke() wrappers; the commands they call are covered in Rust.
        "src/lib/commands.ts",
        // Type-only module, erased at runtime.
        "src/lib/types.ts",
      ],
      // Ratchet: raise these as coverage improves so it cannot regress.
      thresholds: {
        statements: 86,
        branches: 84,
        functions: 83,
        lines: 86,
      },
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
