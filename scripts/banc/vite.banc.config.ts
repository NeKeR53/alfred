// Interface d’Alfred servie au navigateur sans écran du banc : même configuration, son port, son cache, sans rechargement.
import { defineConfig, mergeConfig } from "vite";
import base from "../../vite.config";

export default defineConfig(
  mergeConfig(base, {
    cacheDir: process.env.BANC_VITE_CACHE,
    optimizeDeps: { entries: ["src/main.tsx"] },
    server: {
      host: "127.0.0.1",
      fs: { strict: false },
      port: Number(process.env.BANC_VITE_PORT),
      hmr: false,
      watch: null,
    },
  }),
);
