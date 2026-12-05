import { defineConfig } from "vite";
import { devtools } from "@tanstack/devtools-vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import viteReact from "@vitejs/plugin-react";
import { VitePWA } from "vite-plugin-pwa";
import viteTsConfigPaths from "vite-tsconfig-paths";
import { fileURLToPath, URL } from "url";
import { nitro } from "nitro/vite";

// Local preview only: the v2 Rust service is deployed separately.
const v2DevProxy = {
  "/v2": "http://127.0.0.1:3001",
  "/v2/**": "http://127.0.0.1:3001",
};

const config = defineConfig({
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
    dedupe: ["react", "react-dom"],
  },
  build: {
    sourcemap: true,
  },
  plugins: [
    devtools({
      eventBusConfig: {
        port: Number(process.env.TANSTACK_DEVTOOLS_PORT ?? 42069),
      },
    }),
    nitro({ devProxy: v2DevProxy }),
    viteTsConfigPaths({
      projects: ["./tsconfig.json"],
    }),
    tanstackStart(),
    viteReact(),
    VitePWA({
      outDir: ".output/public",
      injectRegister: null,
      manifestFilename: "manifest.json",
      registerType: "prompt",
      useCredentials: true,
      workbox: {
        navigateFallback: undefined,
      },
      manifest: {
        short_name: "Janus",
        name: "Janus",
        start_url: "/",
        display: "standalone",
        theme_color: "#d53f8c",
        background_color: "#141218",
        icons: [
          {
            src: "/icon-192.png",
            sizes: "192x192",
            type: "image/png",
          },
          {
            src: "/icon-512.png",
            sizes: "512x512",
            type: "image/png",
          },
        ],
      },
    }),
  ],
});

export default config;
