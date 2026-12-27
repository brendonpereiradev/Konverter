import { defineConfig } from "vite";

export default defineConfig({
  clearScreen: false,
  server: { port: 5187, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  build: { target: "chrome130" },
});
