import * as pdfjs from "pdfjs-dist";
import workerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";
import { readFile } from "@tauri-apps/plugin-fs";
import { readBinaryFile } from "./api";
import { unpackFrame } from "./ipc";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

export interface TextItemData {
  str: string;
  x: number;
  y: number;
  width: number;
  height: number;
  fontName?: string;
  fontSize?: number;
}

export interface PdfLink {
  rect: [number, number, number, number];
  url?: string;
  destPage?: number;
}

export type PdfFieldType = "text" | "multiline" | "checkbox" | "radio" | "choice" | "pushbutton";

export interface PdfFormField {
  id: string;
  name: string;
  type: PdfFieldType;
  rect: [number, number, number, number];
  rectPt: [number, number, number, number];
  value: string;
  buttonValue?: string;
  options?: string[];
  readOnly?: boolean;
}

export interface PageSize {
  width: number;
  height: number;
}

export interface RenderOptions {
  /**
   * Draw straight into this canvas (it is resized to fit) and save the copy.
   * The page appears while it is being drawn, so only use this for a canvas
   * that shows nothing yet; otherwise it blinks.
   */
  canvas?: HTMLCanvasElement;
  /** Drops the render, whether it is still waiting or already drawing. */
  signal?: AbortSignal;
  /** Render this page before others that are waiting. */
  urgent?: boolean;
}

/** Where a link or bookmark leads: a name or an explicit `[page, view...]` array. */
export type PdfDestination = string | unknown[] | null;

/** A bookmark of the document, with the ones below it. */
export interface OutlineItem {
  title: string;
  bold: boolean;
  italic: boolean;
  dest: PdfDestination;
  /** Whether the author wants the entries below to be visible at first. */
  open: boolean;
  items: OutlineItem[];
}

/** Handle around an open pdf.js document. Always `destroy()` when done. */
export interface PdfDocHandle {
  path: string;
  pageCount: number;
  /** Size of page 1: a good guess for pages whose size is not known yet. */
  estimatedPageSize: PageSize;
  renderPage(page: number, scale: number, options?: RenderOptions): Promise<HTMLCanvasElement>;
  getPageDimensions(page: number): Promise<PageSize>;
  /** Size of a page if it is already known. */
  knownPageDimensions(page: number): PageSize | undefined;
  /**
   * Looks a page size up in the background, in small batches that wait for
   * page rendering. Returns a function that withdraws the request.
   */
  requestPageDimensions(page: number, onSize: (size: PageSize) => void): () => void;
  renderTextLayer(page: number, scale: number, container: HTMLElement, signal?: AbortSignal): Promise<void>;
  getPageLinks(page: number, scale: number): Promise<PdfLink[]>;
  /** Bookmarks of the document; empty if it has none. */
  getOutline(): Promise<OutlineItem[]>;
  /** Page number a destination points to, if it exists. */
  getDestinationPage(dest: PdfDestination): Promise<number | undefined>;
  hasFormFields(): Promise<boolean>;
  getPageFormFields(page: number, scale: number): Promise<PdfFormField[]>;
  getPageText(page: number): Promise<string>;
  getPageTextItems(page: number): Promise<TextItemData[]>;
  destroy(): Promise<void>;
}

/** True for the rejection of a `renderPage` call that was aborted. */
export function isRenderCancelled(error: unknown): boolean {
  return error instanceof pdfjs.RenderingCancelledException;
}

function throwIfAborted(signal?: AbortSignal) {
  if (signal?.aborted) throw new pdfjs.RenderingCancelledException("Rendering cancelled");
}

/** Lower runs first. From `sizes` on, work waits until no page is rendering. */
const Rank = { urgent: 0, page: 1, sizes: 2, thumbnail: 3 } as const;

/** Pages rendered below this scale are thumbnails. */
const THUMBNAIL_SCALE = 0.5;

interface QueuedJob {
  rank: number;
  start: () => Promise<void>;
}

/**
 * Orders the work of one document. The sidebar asks for every thumbnail as
 * soon as a file opens; without this, the visible page competes with them all.
 */
class RenderQueue {
  static readonly #maxPages = 2;
  // Drawing waits for animation frames, so thumbnails need some overlap to be
  // quick; each one of a scan holds a full-size decoded image meanwhile.
  static readonly #maxBackground = 6;
  #waiting: QueuedJob[] = [];
  #pages = 0;
  #background = 0;

  run<T>(rank: number, task: () => Promise<T>, signal?: AbortSignal): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const start = () => {
        signal?.removeEventListener("abort", onAbort);
        return task().then(resolve, reject);
      };
      const job: QueuedJob = { rank, start };
      const onAbort = () => {
        this.#waiting = this.#waiting.filter((j) => j !== job);
        reject(new pdfjs.RenderingCancelledException("Rendering cancelled"));
        this.#next();
      };
      if (signal?.aborted) return onAbort();
      signal?.addEventListener("abort", onAbort, { once: true });
      this.#waiting.push(job);
      this.#next();
    });
  }

  #next() {
    while (this.#waiting.length > 0) {
      const job = this.#waiting.reduce((best, j) => (j.rank < best.rank ? j : best));
      const isPage = job.rank < Rank.sizes;
      const mustWait = isPage
        ? this.#pages >= RenderQueue.#maxPages
        : this.#pages > 0 || this.#background >= RenderQueue.#maxBackground;
      if (mustWait) return;
      this.#waiting.splice(this.#waiting.indexOf(job), 1);
      if (isPage) this.#pages++;
      else this.#background++;
      void job.start().finally(() => {
        if (isPage) this.#pages--;
        else this.#background--;
        this.#next();
      });
    }
  }
}

const pdfjsPacks = new Map<string, Promise<Map<string, Uint8Array>>>();

/**
 * Reads one file from a pack that vite.config.ts builds from pdfjs-dist. The
 * packs are part of the app and are loaded once a document needs them.
 */
async function readPackedFile(packName: string, file: string): Promise<Uint8Array> {
  let pack = pdfjsPacks.get(packName);
  if (!pack) {
    pack = fetch(`/pdfjs/${packName}.bin`)
      .then((response) => response.arrayBuffer())
      .then((body) => {
        const { meta: names, blobs } = unpackFrame<string[]>(body);
        return new Map(names.map((name, i) => [name, blobs[i]]));
      });
    pdfjsPacks.set(packName, pack);
  }
  const data = (await pack).get(file);
  if (!data) throw new Error(`${file} is not part of ${packName}`);
  // A copy: pdf.js posts it to the worker, which would clone the whole pack
  return data.slice();
}

/** Character maps, without which non-embedded CJK text stays invisible. */
class PackedCMapReaderFactory {
  async fetch({ name }: { name: string }) {
    return { cMapData: await readPackedFile("cmaps", `${name}.bcmap`), isCompressed: true };
  }
}

/** Symbol and ZapfDingbats, for which Windows has no exact replacement. */
class PackedStandardFontDataFactory {
  fetch({ filename }: { filename: string }) {
    return readPackedFile("standard_fonts", filename);
  }
}

async function readPdfFile(path: string): Promise<Uint8Array> {
  try {
    return await readBinaryFile(path);
  } catch (e) {
    console.warn("readBinaryFile failed, falling back to plugin-fs readFile:", e);
    try {
      return await readFile(path);
    } catch {
      // The first error says what is wrong with the file; this one would only
      // say that the fallback has no access to it.
      throw e;
    }
  }
}

/**
 * Opens a local PDF through pdf.js. File bytes are read via the native Rust
 * command (bypassing webview scope limitations) or Tauri fs plugin and handed
 * to the worker — nothing ever leaves the machine.
 *
 * pdf.js moves the bytes to its worker, which empties the caller's buffer.
 * `customData` is therefore copied, unless the caller gives it up (`transfer`).
 */
export async function openPdf(
  path: string,
  customData?: Uint8Array,
  { transfer = false }: { transfer?: boolean } = {},
): Promise<PdfDocHandle> {
  let data: Uint8Array;
  if (customData && customData.length > 0) {
    data = transfer ? customData : customData.slice(0);
  } else {
    data = await readPdfFile(path);
  }
  const doc = await pdfjs.getDocument({
    data,
    CMapReaderFactory: PackedCMapReaderFactory,
    StandardFontDataFactory: PackedStandardFontDataFactory,
  }).promise;
  let destroyed = false;

  async function destinationPage(dest: PdfDestination | undefined): Promise<number | undefined> {
    try {
      const target = (typeof dest === "string" ? await doc.getDestination(dest) : dest)?.[0];
      if (target === undefined || target === null) return undefined;
      // Some writers store the page index itself instead of a reference to the page.
      const index = typeof target === "number" ? target : await doc.getPageIndex(target as never);
      return index >= 0 && index < doc.numPages ? index + 1 : undefined;
    } catch {
      return undefined;
    }
  }

  const queue = new RenderQueue();
  const sizes = new Map<number, PageSize>();
  const sizeRequests = new Set<{ page: number; onSize: (size: PageSize) => void }>();
  let sizesRunning = false;

  async function loadPageSize(page: number): Promise<PageSize> {
    if (destroyed) throw new Error("document closed");
    const known = sizes.get(page);
    if (known) return known;
    const viewport = (await doc.getPage(page)).getViewport({ scale: 1.0 });
    const size = { width: viewport.width, height: viewport.height };
    sizes.set(page, size);
    return size;
  }

  async function loadRequestedSizes() {
    if (sizesRunning) return;
    sizesRunning = true;
    try {
      while (sizeRequests.size > 0 && !destroyed) {
        await queue.run(Rank.sizes, async () => {
          const batch = [...sizeRequests].slice(0, 32);
          for (const request of batch) sizeRequests.delete(request);
          const loaded = await Promise.all(batch.map((r) => loadPageSize(r.page).catch(() => null)));
          // Reported together, so the page list is laid out once per batch.
          batch.forEach((request, i) => {
            const size = loaded[i];
            if (size) request.onSize(size);
          });
        });
      }
    } finally {
      sizesRunning = false;
    }
  }

  const estimatedPageSize = await loadPageSize(1).catch(() => ({ width: 595, height: 842 }));

  return {
    path,
    pageCount: doc.numPages,
    estimatedPageSize,

    renderPage(page: number, scale: number, options: RenderOptions = {}): Promise<HTMLCanvasElement> {
      const { signal } = options;
      const rank = options.urgent ? Rank.urgent : scale < THUMBNAIL_SCALE ? Rank.thumbnail : Rank.page;
      return queue.run(rank, async () => {
        if (destroyed) throw new Error("document closed");
        const pdfPage = await doc.getPage(page);
        throwIfAborted(signal);
        const viewport = pdfPage.getViewport({ scale });
        const canvas = options.canvas ?? document.createElement("canvas");
        canvas.width = Math.ceil(viewport.width);
        canvas.height = Math.ceil(viewport.height);
        const task = pdfPage.render({ canvasContext: canvas.getContext("2d")!, viewport });
        const cancel = () => task.cancel();
        signal?.addEventListener("abort", cancel, { once: true });
        try {
          await task.promise;
        } finally {
          signal?.removeEventListener("abort", cancel);
          pdfPage.cleanup();
        }
        return canvas;
      }, signal);
    },

    getPageDimensions: loadPageSize,

    knownPageDimensions: (page: number) => sizes.get(page),

    requestPageDimensions(page: number, onSize: (size: PageSize) => void): () => void {
      const request = { page, onSize };
      sizeRequests.add(request);
      void loadRequestedSizes();
      return () => sizeRequests.delete(request);
    },

    async renderTextLayer(
      page: number,
      scale: number,
      container: HTMLElement,
      signal?: AbortSignal,
    ): Promise<void> {
      if (destroyed) throw new Error("document closed");
      container.innerHTML = "";
      const pdfPage = await doc.getPage(page);
      const viewport = pdfPage.getViewport({ scale });
      const textContent = await pdfPage.getTextContent();
      throwIfAborted(signal);
      const textLayer = new (pdfjs as any).TextLayer({
        textContentSource: textContent,
        container,
        viewport,
      });
      await textLayer.render();
      pdfPage.cleanup();
    },

    async getPageLinks(page: number, scale: number): Promise<PdfLink[]> {
      if (destroyed) throw new Error("document closed");
      const pdfPage = await doc.getPage(page);
      const viewport = pdfPage.getViewport({ scale });
      const annotations = await pdfPage.getAnnotations();
      const links: PdfLink[] = [];
      for (const ann of annotations) {
        if (ann.subtype === "Link") {
          const destPage = await destinationPage(ann.dest);
          if (ann.rect && ann.rect.length === 4) {
            const viewRect = viewport.convertToViewportRectangle(ann.rect);
            const x1 = Math.min(viewRect[0], viewRect[2]);
            const y1 = Math.min(viewRect[1], viewRect[3]);
            const x2 = Math.max(viewRect[0], viewRect[2]);
            const y2 = Math.max(viewRect[1], viewRect[3]);
            links.push({
              rect: [x1, y1, x2, y2],
              url: ann.url,
              destPage,
            });
          }
        }
      }
      pdfPage.cleanup();
      return links;
    },

    async getOutline(): Promise<OutlineItem[]> {
      if (destroyed) throw new Error("document closed");
      type RawItem = Awaited<ReturnType<typeof doc.getOutline>>[number];
      const convert = (item: RawItem): OutlineItem => ({
        title: item.title.trim(),
        bold: item.bold,
        italic: item.italic,
        dest: item.dest,
        open: (item.count ?? 0) > 0,
        items: item.items.map(convert),
      });
      // Null, not an empty array, for documents without bookmarks.
      return ((await doc.getOutline()) ?? []).map(convert);
    },

    getDestinationPage: destinationPage,

    async hasFormFields(): Promise<boolean> {
      if (destroyed) throw new Error("document closed");
      return (await doc.getFieldObjects()) !== null;
    },

    async getPageFormFields(page: number, scale: number): Promise<PdfFormField[]> {
      if (destroyed) throw new Error("document closed");
      const pdfPage = await doc.getPage(page);
      const viewport = pdfPage.getViewport({ scale });
      const viewport1 = pdfPage.getViewport({ scale: 1.0 });
      const annotations = await pdfPage.getAnnotations();
      const fields: PdfFormField[] = [];

      for (const ann of annotations) {
        if (ann.subtype === "Widget" && ann.fieldName && ann.rect && ann.rect.length === 4) {
          const viewRect = viewport.convertToViewportRectangle(ann.rect);
          const x1 = Math.min(viewRect[0], viewRect[2]);
          const y1 = Math.min(viewRect[1], viewRect[3]);
          const x2 = Math.max(viewRect[0], viewRect[2]);
          const y2 = Math.max(viewRect[1], viewRect[3]);

          const viewRect1 = viewport1.convertToViewportRectangle(ann.rect);
          const x1_pt = Math.min(viewRect1[0], viewRect1[2]);
          const y1_pt = Math.min(viewRect1[1], viewRect1[3]);
          const x2_pt = Math.max(viewRect1[0], viewRect1[2]);
          const y2_pt = Math.max(viewRect1[1], viewRect1[3]);

          let fieldType: PdfFieldType = ann.multiLine ? "multiline" : "text";
          if (ann.fieldType === "Btn") {
            if (ann.radioButton) {
              fieldType = "radio";
            } else if (ann.pushbutton || (!ann.checkBox && !ann.radioButton && ann.fieldValue === null && !ann.buttonValue)) {
              fieldType = "pushbutton";
            } else {
              fieldType = "checkbox";
            }
          } else if (ann.fieldType === "Ch") {
            fieldType = "choice";
          }

          let optList: string[] | undefined = undefined;
          if (ann.options && Array.isArray(ann.options)) {
            optList = ann.options.map((o: any) =>
              typeof o === "string" ? o : (o.displayValue || o.exportValue || String(o))
            );
          }

          let value = Array.isArray(ann.fieldValue) ? ann.fieldValue[0] : ann.fieldValue;
          // Lists store one text and show another one.
          value = ann.options?.find?.((o: any) => o?.exportValue === value)?.displayValue ?? value;

          fields.push({
            id: ann.id || ann.fieldName,
            name: ann.fieldName,
            type: fieldType,
            rect: [x1, y1, x2, y2],
            rectPt: [x1_pt, y1_pt, x2_pt, y2_pt],
            value: value ? String(value) : "",
            buttonValue: ann.buttonValue ? String(ann.buttonValue) : undefined,
            options: optList,
            readOnly: Boolean(ann.readOnly),
          });
        }
      }
      pdfPage.cleanup();
      return fields;
    },


    async getPageText(page: number): Promise<string> {
      if (destroyed) throw new Error("document closed");
      const pdfPage = await doc.getPage(page);
      const textContent = await pdfPage.getTextContent();
      pdfPage.cleanup();

      if (!textContent.items || textContent.items.length === 0) {
        return "";
      }

      let text = "";
      let lastY: number | null = null;
      let lastXEnd: number | null = null;

      for (const rawItem of textContent.items) {
        const item = rawItem as any;
        const str = item.str ?? "";
        if (!str && !item.hasEOL) continue;

        const [, , , , tx, ty] = item.transform || [0, 0, 0, 0, 0, 0];
        const width = item.width || 0;

        if (lastY !== null && Math.abs(ty - lastY) > 5) {
          // Significant vertical jump -> new line
          text += "\n";
          lastXEnd = null;
        } else if (item.hasEOL) {
          text += str + "\n";
          lastY = null;
          lastXEnd = null;
          continue;
        } else if (
          lastXEnd !== null &&
          tx > lastXEnd + 3 &&
          !text.endsWith(" ") &&
          !text.endsWith("\n") &&
          !text.endsWith("\t") &&
          !str.startsWith(" ")
        ) {
          // Horizontal gap: if gap is large (>15pt), treat as column separator tab
          if (tx > lastXEnd + 15) {
            text += "\t";
          } else {
            text += " ";
          }
        }

        text += str;
        lastY = ty;
        lastXEnd = tx + width;
      }

      return text.trim();
    },

    async getPageTextItems(page: number): Promise<TextItemData[]> {
      if (destroyed) throw new Error("document closed");
      const pdfPage = await doc.getPage(page);
      const viewport = pdfPage.getViewport({ scale: 1.0 });
      const textContent = await pdfPage.getTextContent();
      const styles = (textContent as any).styles || {};
      const items: TextItemData[] = [];
      for (const item of textContent.items as any[]) {
        if (!item.str || !item.str.trim()) continue;
        const [scaleX, skewY, , scaleY, tx, ty] = item.transform;
        const [vx, vy] = viewport.convertToViewportPoint(tx, ty);
        const fontSize = Math.hypot(scaleX || 0, skewY || 0) || Math.abs(scaleY) || 12;
        const itemHeight = Math.abs(scaleY) || fontSize || 12;
        const rawFont = item.fontName || "";
        // Strip pdf.js internal document/font counter prefixes like "g_d16_f1" or "f1"
        const cleanFontId = rawFont.replace(/^g_d\d+_/i, "").replace(/^f\d+$/i, "");
        const family = styles[rawFont]?.fontFamily || "";
        const styleFamily =
          cleanFontId && family
            ? `${cleanFontId}_${family}`
            : cleanFontId || family || "Default";
        items.push({
          str: item.str,
          x: vx,
          y: vy - itemHeight,
          width: item.width || (item.str.length * fontSize * 0.52),
          height: itemHeight,
          fontName: styleFamily,
          fontSize: Math.round(fontSize * 10) / 10,
        });
      }
      pdfPage.cleanup();
      return items;
    },

    async destroy() {
      destroyed = true;
      sizeRequests.clear();
      sizes.clear();
      await doc.destroy();
    },
  };
}
