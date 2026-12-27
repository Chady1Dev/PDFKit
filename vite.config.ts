import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { defineConfig, type Plugin } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { packFrame } from "./src/lib/ipc";

const PDFJS_DIR = join(import.meta.dirname, "node_modules", "pdfjs-dist");

/**
 * Files pdf.js needs for text whose font is not embedded, each set packed into
 * one file (read by `src/lib/pdf.ts`). The 168 character maps largely repeat
 * each other: packed together they add 0.4 MB to the installer, separately 1.1 MB.
 *
 * Of the substitute fonts only these two are ever requested. For the others
 * pdf.js uses Arial, Times New Roman and Courier New, which Windows has.
 */
const PDFJS_PACKS: Record<string, (file: string) => boolean> = {
  cmaps: () => true,
  standard_fonts: (file) => ["FoxitSymbol.pfb", "FoxitDingbats.pfb", "LICENSE_FOXIT"].includes(file),
};

function pdfjsAssets(): Plugin {
  const pack = (name: string) => {
    const files = readdirSync(join(PDFJS_DIR, name)).filter(PDFJS_PACKS[name]);
    return packFrame(files, files.map((file) => readFileSync(join(PDFJS_DIR, name, file))));
  };
  return {
    name: "pdfjs-assets",
    generateBundle() {
      for (const name of Object.keys(PDFJS_PACKS)) {
        this.emitFile({ type: "asset", fileName: `pdfjs/${name}.bin`, source: pack(name) });
      }
    },
    configureServer(server) {
      for (const name of Object.keys(PDFJS_PACKS)) {
        server.middlewares.use(`/pdfjs/${name}.bin`, (_req, res) => {
          res.end(pack(name));
        });
      }
    },
  };
}

// Tauri dev expects a fixed port and no auto-open.
export default defineConfig({
  plugins: [svelte(), pdfjsAssets()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: "es2022",
    chunkSizeWarningLimit: 1200,
  },
});
