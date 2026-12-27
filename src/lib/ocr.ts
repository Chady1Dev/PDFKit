import { invoke } from "@tauri-apps/api/core";
import type { OpResult } from "./api";

/** Mirrors `OcrLanguage` in src-tauri/src/commands/ocr/engine.rs */
export interface OcrLanguage {
  tag: string;
  name: string;
}

/**
 * Mirrors `PageText` in src-tauri/src/commands/ocr/text_layer.rs:
 * "none" needs recognition, "present" has selectable text of its own,
 * "layer" already carries a text layer written by PDFKit.
 */
export type PageTextState = "none" | "present" | "layer";

/** Mirrors `OcrSessionInfo` in src-tauri/src/commands/ocr.rs */
export interface OcrSessionInfo {
  id: number;
  pages: { page: number; text: PageTextState }[];
}

/** Mirrors `OcrPageText` in src-tauri/src/commands/ocr.rs */
export interface OcrPageText {
  page: number;
  text: string;
  word_count: number;
}

export interface GrayImage {
  width: number;
  height: number;
  pixels: Uint8Array;
}

export const ocrLanguages = () => invoke<OcrLanguage[]>("ocr_languages");

export const ocrStart = (input: string) => invoke<OcrSessionInfo>("ocr_start", { input });

/** Sends the pixels as a raw request body; the arguments go into headers. */
export const ocrRecognizePage = (
  session: number,
  page: number,
  language: string,
  force: boolean,
  image: GrayImage
) =>
  invoke<OcrPageText>("ocr_recognize_page", image.pixels, {
    headers: {
      "x-ocr-session": String(session),
      "x-ocr-page": String(page),
      "x-ocr-width": String(image.width),
      "x-ocr-height": String(image.height),
      "x-ocr-language": language,
      "x-ocr-force": force ? "1" : "0",
    },
  });

export const ocrSavePdf = (session: number, output: string) =>
  invoke<OpResult>("ocr_save_pdf", { session, output });

export const ocrSaveText = (session: number, output: string) =>
  invoke<void>("ocr_save_text", { session, output });

export const ocrClose = (session: number) => invoke<void>("ocr_close", { session });

const TARGET_DPI = 300;
/** An A3 page at 300 DPI has 17 million pixels; larger pages get fewer DPI. */
const MAX_PIXELS = 18_000_000;
const MAX_SIDE = 10_000;

/** pdf.js scale at which a page of the given size (in points) is recognised. */
export function ocrScale(widthPt: number, heightPt: number): number {
  return Math.min(
    TARGET_DPI / 72,
    Math.sqrt(MAX_PIXELS / (widthPt * heightPt)),
    MAX_SIDE / Math.max(widthPt, heightPt)
  );
}

/** Reads a canvas as grayscale, in strips so that no full RGBA copy is made. */
export function canvasToGray(canvas: HTMLCanvasElement): GrayImage {
  const { width, height } = canvas;
  const ctx = canvas.getContext("2d")!;
  const pixels = new Uint8Array(width * height);
  const stripRows = 256;
  let out = 0;
  for (let top = 0; top < height; top += stripRows) {
    const rgba = ctx.getImageData(0, top, width, Math.min(stripRows, height - top)).data;
    for (let i = 0; i < rgba.length; i += 4) {
      pixels[out++] = (rgba[i] * 77 + rgba[i + 1] * 150 + rgba[i + 2] * 29) >> 8;
    }
  }
  return { width, height, pixels };
}

/**
 * Parses "1-3, 7" into sorted page numbers. Returns null if anything in it is
 * not a page of the document.
 */
export function parsePageRange(text: string, pageCount: number): number[] | null {
  const pages = new Set<number>();
  for (const part of text.split(",").map((p) => p.trim()).filter(Boolean)) {
    const match = part.match(/^(\d+)(?:\s*-\s*(\d+))?$/);
    if (!match) return null;
    const start = Number(match[1]);
    const end = match[2] ? Number(match[2]) : start;
    if (start < 1 || end < start || end > pageCount) return null;
    for (let page = start; page <= end; page++) pages.add(page);
  }
  return pages.size > 0 ? [...pages].sort((a, b) => a - b) : null;
}
