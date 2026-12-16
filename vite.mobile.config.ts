import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import fs from "fs";
import path from "path";

/**
 * Dedicated Vite build for the CloudLab Mobile Companion (embedded PWA + native Capacitor Android/iOS).
 * Produces deterministic `mobile-dist/mobile.html` (plus `index.html` for Capacitor),
 * `mobile-dist/mobile.js`, `mobile-dist/mobile.css`, and `mobile-dist/icon.svg`.
 */
function copyNativeMobileAssets() {
  return {
    name: "copy-native-mobile-assets",
    closeBundle() {
      const outDir = path.resolve(__dirname, "mobile-dist");
      const mobileHtml = path.join(outDir, "mobile.html");
      const indexHtml = path.join(outDir, "index.html");
      if (fs.existsSync(mobileHtml)) {
        fs.copyFileSync(mobileHtml, indexHtml);
      }
      const logoSrc = path.resolve(__dirname, "public/cloudlab-logo.svg");
      const logoDst = path.join(outDir, "icon.svg");
      if (fs.existsSync(logoSrc)) {
        fs.copyFileSync(logoSrc, logoDst);
      }
    },
  };
}

export default defineConfig({
  plugins: [react(), copyNativeMobileAssets()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  base: "/",
  build: {
    outDir: "mobile-dist",
    emptyOutDir: true,
    cssCodeSplit: false,
    assetsInlineLimit: 524288,
    rollupOptions: {
      input: path.resolve(__dirname, "mobile.html"),
      output: {
        inlineDynamicImports: true,
        entryFileNames: "mobile.js",
        assetFileNames: (info) => {
          if (info.name && info.name.endsWith(".css")) return "mobile.css";
          return "assets/[name][extname]";
        },
      },
    },
  },
});
