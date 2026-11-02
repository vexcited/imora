import solid from "@solidjs/vite-plugin";
import unocss from "unocss/vite";
import icons from "unplugin-icons/vite";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [unocss(), icons({ compiler: "solid" }), solid()],
  server: {
    port: 5173,
    proxy: {
      "/api": { target: process.env.IMORA_API ?? "http://localhost:2284", ws: true },
      "/.well-known/webauthn": process.env.IMORA_API ?? "http://localhost:2284",
    },
  },
});
