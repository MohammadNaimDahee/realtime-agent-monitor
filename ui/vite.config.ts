import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// In dev, proxy to a running daemon. The daemon rejects foreign Origin headers,
// so rewrite them to the daemon's own origin. The dev page has no dashboard cookie, so the
// proxy adds the access token (from FLEETPERCH_TOKEN, e.g.
// `FLEETPERCH_TOKEN=$(cat ~/.fleetperch/token) pnpm -C ui dev`); it never reaches the browser.
const daemon = "http://127.0.0.1:7420";
const auth: Record<string, string> = process.env.FLEETPERCH_TOKEN ? { "x-fleetperch-token": process.env.FLEETPERCH_TOKEN.trim() } : {};

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    proxy: {
      "/api": {
        target: daemon,
        changeOrigin: true,
        headers: { origin: daemon, ...auth },
      },
      "/ws": {
        target: daemon,
        ws: true,
        changeOrigin: true,
        headers: { origin: daemon, ...auth },
      },
    },
  },
  build: { outDir: "dist", emptyOutDir: true, sourcemap: false },
});
