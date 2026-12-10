import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// In dev, proxy to a running daemon. The daemon rejects foreign Origin headers,
// so rewrite them to the daemon's own origin.
const daemon = "http://127.0.0.1:7420";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    proxy: {
      "/api": {
        target: daemon,
        changeOrigin: true,
        headers: { origin: daemon },
      },
      "/ws": {
        target: daemon,
        ws: true,
        changeOrigin: true,
        headers: { origin: daemon },
      },
    },
  },
  build: { outDir: "dist", emptyOutDir: true, sourcemap: false },
});
