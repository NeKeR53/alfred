import { defineConfig } from "vitest/config";
import { reactWithCompiler } from "./reactCompiler";
import { alias } from "./vite.config";

export default defineConfig({
  plugins: [reactWithCompiler()],
  resolve: { alias },
  test: {
    environment: "jsdom",
    include: ["tests/**/*.test.{ts,tsx}", "src/**/*.test.{ts,tsx}"],
    setupFiles: ["./tests/setup.ts"],
    restoreMocks: true,
    clearMocks: true,
    // jsdom fournit `localStorage` aux tests ; celui, expérimental, de Node ne sert pas et avertit à chaque worker.
    execArgv: ["--no-experimental-webstorage"],
  },
});
