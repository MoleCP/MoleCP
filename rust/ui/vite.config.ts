import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

// Tauri expects a fixed dev port and no browser auto-open; the build goes to dist/ (tauri.conf.json frontendDist).
export default defineConfig({
  plugins: [vue()],
  clearScreen: false,
  server: { port: 5199, strictPort: true },
  build: { target: "es2022", outDir: "dist", emptyOutDir: true, sourcemap: false },
});
