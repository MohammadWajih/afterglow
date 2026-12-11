import { defineConfig } from "vite";

// Tauri loads the dev server in dev and the built `dist/` in release. Only the
// Settings window is a web page: the wallpapers and the edge strips are native
// (native/). The web wallpapers 0.1.x built here, and the dev server's
// reference-still tool, are in git history (the tag v0.1.25).
export default defineConfig({
  clearScreen: false,
  // a new id each build: the wallpaper cards' kept stills are made again (src/stills.js)
  define: { __BUILD_ID__: JSON.stringify(String(Date.now())) },
  server: {
    port: 5173,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "es2022",
    outDir: "dist",
  },
});
