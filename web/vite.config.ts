import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig(({ mode }) => ({
  base: "./",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  server: {
    port: 5173,
    proxy: {
      "/api": {
        target: "http://127.0.0.1:8443",
        changeOrigin: true,
        ws: true,
      },
    },
  },
  build: {
    outDir: process.env.DIDVAN_WEB_DIST || "dist",
    emptyOutDir: mode !== "backup",
    sourcemap: false,
    rollupOptions: mode === "backup" ? { input: "backup.html" } : {
      output: {
        manualChunks(id: string) {
          if (id.includes("monaco-editor") || id.includes("@monaco-editor")) {
            return "vendor-monaco";
          }
          if (id.includes("/echarts/") || id.includes("/zrender/")) {
            return "vendor-echarts";
          }
          if (id.includes("/cobe/")) {
            return "vendor-cobe";
          }
          if (id.includes("country-flag")) {
            return "vendor-country-flag";
          }
          if (id.includes("@xyflow")) {
            return "vendor-xyflow";
          }
          return undefined;
        },
      },
    },
  },
}));
