import { defineConfig } from "vite";
import { devtools } from "@tanstack/devtools-vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import viteReact from "@vitejs/plugin-react";
import { VitePWA } from "vite-plugin-pwa";
import viteTsConfigPaths from "vite-tsconfig-paths";
import { fileURLToPath, URL } from "url";
import { nitro } from "nitro/vite";
import { parseV1PublicBase } from "./tools/V1PublicBase";

// After the root cutover, v1 and v2 share the same path shapes on different
// ports. Drive each process directly (verify-janus / preview-local); do not
// proxy overlapping `/` routes through the v1 Vite server.
const v1PublicBase = parseV1PublicBase(process.env.JANUS_V1_PUBLIC_BASE);

const config = defineConfig({
  base: v1PublicBase.viteBase,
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
    nitro(),
    viteTsConfigPaths({
      projects: ["./tsconfig.json"],
    }),
    tanstackStart({
      router: {
        basepath: v1PublicBase.routerBasepath,
      },
    }),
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
        display: "standalone",
        theme_color: "#d53f8c",
        background_color: "#141218",
        icons: [
          {
            src: "icon-192.png",
            sizes: "192x192",
            type: "image/png",
          },
          {
            src: "icon-512.png",
            sizes: "512x512",
            type: "image/png",
          },
        ],
      },
    }),
  ],
});

export default config;
