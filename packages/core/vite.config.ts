import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { resolve } from "node:path";

// The development server of tool/dev's scripts, which screenshot preview.html
// and index.html. What is published is built by apps/web.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { "@": resolve(__dirname, "./src") },
  },
  server: { port: 1420, strictPort: true },
});
