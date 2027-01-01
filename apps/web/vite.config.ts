import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { resolve } from "node:path";

// Builds packages/core as the site: a browser tab, and later a PWA. The
// desktop app shares none of it — it is a program of its own, apps/desktop.
const coreRoot = resolve(__dirname, "../../packages/core");

export default defineConfig({
  root: coreRoot,
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { "@": resolve(coreRoot, "src") },
  },
  // GitHub Pages project site is served under /<repo>/. Override via base if you
  // later use a custom domain or user/organization page.
  base: "/TREM-Lite/",
  // Files served as they are: the sound effects, and the intensity model, which
  // the desktop app downloads from here too.
  publicDir: resolve(coreRoot, "static"),
  build: {
    target: "es2022",
    outDir: resolve(__dirname, "dist"),
    emptyOutDir: true,
    rollupOptions: { input: resolve(coreRoot, "index.html") },
  },
  server: { port: 5173 },
  envPrefix: ["VITE_"],
});
