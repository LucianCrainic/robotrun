import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// `pnpm dev` serves the UI with hot reload and forwards the session channel and
// run artifacts to a running `robotrun-web` (default port 7878).
const backend = process.env.ROBOTRUN_WEB ?? "http://127.0.0.1:7878";

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    proxy: {
      "/ws": { target: backend.replace(/^http/, "ws"), ws: true, changeOrigin: true },
      "/runs": { target: backend, changeOrigin: true },
      "/api": { target: backend, changeOrigin: true },
    },
  },
  build: { target: "es2022", chunkSizeWarningLimit: 1500 },
});
