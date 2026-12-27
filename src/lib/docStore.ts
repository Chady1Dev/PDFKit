import { writable, get } from "svelte/store";
import { openPdf, type PdfDocHandle } from "./pdf";
import { baseName, isPasswordError, openDocument } from "./api";
import { errorText, tr } from "./i18n";
import { addRecentFile } from "./recentFiles";
import { unlockPdfWithPrompt } from "./passwordPromptStore";
import { pushToast } from "./stores";

export interface Annotation {
  id: string;
  type: "stroke" | "highlighter" | "text" | "rect" | "circle" | "arrow" | "line" | "redact" | "image" | "underline" | "strike";
  points?: { x: number; y: number }[];
  x?: number;
  y?: number;
  width?: number;
  height?: number;
  startX?: number;
  startY?: number;
  endX?: number;
  endY?: number;
  text?: string;
  fontSize?: number;
  color?: string;
  fillColor?: string;
  strokeWidth?: number;
  opacity?: number;
  blendMode?: string;
  imageData?: string;
  imageEl?: HTMLImageElement;
  rects?: { x: number; y: number; width: number; height: number }[];
  locked?: boolean;
}

export interface OpenDocument {
  id: string;
  path: string;
  name: string;
  handle: PdfDocHandle;
  pageCount: number;
  currentPage: number;
  scale: number;
  annotations: Record<number, Annotation[]>;
  /** Form fields the user changed since the last save, by field name. */
  formValues?: Record<string, string>;
  hasUnsavedChanges: boolean;
  cleanPdfBytes?: Uint8Array;
  decryptedBytes?: Uint8Array;
  unlockedPassword?: string;
  /** The file on disk is encrypted: it needs a password or restricts what readers may do. */
  isProtected?: boolean;
}

export const openDocs = writable<OpenDocument[]>([]);
export const activeDocId = writable<string | null>(null);

const inFlightOpens = new Map<string, Promise<string>>();

/**
 * Earlier versions also kept annotations, signature images included, in
 * localStorage. The saved PDF already contains them, so remove those copies.
 */
function removeLegacyAnnotationCache() {
  try {
    for (const key of Object.keys(localStorage)) {
      if (key.startsWith("pdfkit_ann_")) localStorage.removeItem(key);
    }
  } catch (e) {
    console.warn("Legacy annotation cache could not be removed:", e);
  }
}
removeLegacyAnnotationCache();

/** Reads the annotations embedded in a file, with their pictures ready to draw. */
async function parseAnnotations(json: string | null): Promise<Record<number, Annotation[]>> {
  if (!json) return {};
  try {
    const annotations: Record<number, Annotation[]> = JSON.parse(json);
    await Promise.all(Object.values(annotations).flat().map(loadAnnotationImage));
    return annotations;
  } catch (e) {
    console.warn("Embedded annotations could not be read:", e);
    return {};
  }
}

/** Makes sure that the picture of an annotation is decoded: drawing an unfinished one shows nothing. */
export async function loadAnnotationImage(item: Annotation): Promise<void> {
  if (item.type !== "image" || typeof item.imageData !== "string") return;
  if (!(item.imageEl instanceof HTMLImageElement)) {
    item.imageEl = new Image();
    item.imageEl.src = item.imageData;
  }
  await item.imageEl.decode().catch(() => console.warn("Annotation image could not be decoded"));
}

const EDITOR_DATA_KEY = new TextEncoder().encode("PDFKit_EditorData");

function hasEditorData(pdf: Uint8Array): boolean {
  for (let at = pdf.indexOf(EDITOR_DATA_KEY[0]); at >= 0; at = pdf.indexOf(EDITOR_DATA_KEY[0], at + 1)) {
    if (EDITOR_DATA_KEY.every((byte, i) => pdf[at + i] === byte)) return true;
  }
  return false;
}

function openErrorText(e: any): string {
  // Names of pdf.js errors; its messages are technical and English.
  const damaged = ["InvalidPDFException", "UnknownErrorException", "FormatError"].includes(e?.name);
  return damaged ? tr("Dosya bozuk veya geçerli bir PDF değil.") : errorText(e);
}

/**
 * Opens a PDF file. If already open and not forceReload, activates it. Otherwise creates a new tab or refreshes.
 * Resolves to "" if it could not be opened; the user has been told why.
 */
export async function openPdfDocument(path: string, forceReload = false): Promise<string> {
  const normPath = path.toLowerCase().replace(/\\/g, "/");
  const current = get(openDocs);
  const existing = current.find((d) => d.path.toLowerCase().replace(/\\/g, "/") === normPath);
  if (existing && !forceReload) {
    activeDocId.set(existing.id);
    return existing.id;
  }

  if (inFlightOpens.has(normPath)) {
    const existingPromise = inFlightOpens.get(normPath)!;
    return existingPromise;
  }

  const openPromise = (async () => {
    try {
      const file = await openDocument(path);

      let annotationsJson = file.annotationsJson;
      let handle: PdfDocHandle;
      let decryptedBytes: Uint8Array | undefined = undefined;
      let unlockedPassword: string | undefined = undefined;

      try {
        try {
          handle = await openPdf(path, file.pdf, { transfer: true });
        } catch (e) {
          if (!file.clean || isPasswordError(e)) throw e;
          console.warn("clean PDF bytes could not be loaded, using original file directly:", e);
          handle = await openPdf(path);
        }
      } catch (openErr) {
        // Files that open with an empty password never get here
        if (!isPasswordError(openErr)) throw openErr;
        const unlocked = await unlockPdfWithPrompt(path);
        if (!unlocked) {
          return "";
        }
        decryptedBytes = unlocked.bytes;
        unlockedPassword = unlocked.password;
        if (hasEditorData(decryptedBytes)) {
          const readable = await openDocument(path, unlockedPassword);
          decryptedBytes = readable.pdf;
          annotationsJson = readable.annotationsJson;
        }
        handle = await openPdf(path, decryptedBytes);
      }

      const id = `doc_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
      const newDoc: OpenDocument = {
        id,
        path,
        name: baseName(path),
        handle,
        pageCount: handle.pageCount,
        currentPage: 1,
        scale: 1.5,
        annotations: await parseAnnotations(annotationsJson),
        hasUnsavedChanges: false,
        isProtected: file.encrypted || unlockedPassword !== undefined,
        ...(decryptedBytes ? { decryptedBytes } : {}),
        ...(unlockedPassword !== undefined ? { unlockedPassword } : {}),
      };

      openDocs.update((docs) => {
        // Double check within atomic update to be 100% sure no duplicate
        const alreadyIn = docs.find((d) => d.path.toLowerCase().replace(/\\/g, "/") === normPath);
        if (alreadyIn) return docs;
        return [...docs, newDoc];
      });
      activeDocId.set(id);
      addRecentFile(path, newDoc.name, newDoc.pageCount);
      return id;
    } catch (e) {
      console.warn("PDF could not be opened:", path, e);
      pushToast(tr("{name} açılamadı: {error}", { name: baseName(path), error: openErrorText(e) }), "error");
      return "";
    } finally {
      inFlightOpens.delete(normPath);
    }
  })();

  inFlightOpens.set(normPath, openPromise);
  return openPromise;
}

/** The document as it is now. The store replaces document objects, so look it up again after an `await`. */
export function findDocument(docId: string): OpenDocument | undefined {
  return get(openDocs).find((d) => d.id === docId);
}

/** Changes some properties of a document, whether it is the visible one or not. */
export function updateDocument(docId: string, changes: Partial<OpenDocument>) {
  openDocs.update((docs) => docs.map((d) => (d.id === docId ? { ...d, ...changes } : d)));
}

/** Remembers the new value of a form field until the document is saved. */
export function setFormValue(docId: string, name: string, value: string) {
  updateDocument(docId, {
    formValues: { ...findDocument(docId)?.formValues, [name]: value },
    hasUnsavedChanges: true,
  });
}

/** Closes an open document and destroys its pdf.js handle. */
export async function closePdfDocument(id: string): Promise<void> {
  const docs = get(openDocs);
  const doc = docs.find((d) => d.id === id);
  if (doc) {
    try {
      await doc.handle.destroy();
    } catch (e) {
      console.warn("Error destroying doc handle:", e);
    }
  }

  const remaining = docs.filter((d) => d.id !== id);
  openDocs.set(remaining);

  if (get(activeDocId) === id) {
    activeDocId.set(remaining.length > 0 ? remaining[remaining.length - 1].id : null);
  }
}

/** Updates annotations for a specific page of a document. */
export function setPageAnnotations(docId: string, page: number, anns: Annotation[]) {
  openDocs.update((docs) =>
    docs.map((d) => {
      if (d.id !== docId) return d;
      return {
        ...d,
        annotations: {
          ...d.annotations,
          [page]: anns,
        },
        hasUnsavedChanges: true,
      };
    })
  );
}

/** Marks document as modified (e.g. after watermark removal or other non-annotation edit). */
export function markDocumentModified(docId: string, cleanPdfBytes?: Uint8Array) {
  openDocs.update((docs) =>
    docs.map((d) => {
      if (d.id !== docId) return d;
      return {
        ...d,
        hasUnsavedChanges: true,
        ...(cleanPdfBytes ? { cleanPdfBytes } : {}),
      };
    })
  );
}

/** Sets active page for a document. */
export function updateDocPage(docId: string, page: number) {
  openDocs.update((docs) =>
    docs.map((d) => (d.id === docId ? { ...d, currentPage: page } : d))
  );
}

/** Sets zoom scale for a document. */
export function updateDocScale(docId: string, scale: number) {
  openDocs.update((docs) =>
    docs.map((d) => (d.id === docId ? { ...d, scale } : d))
  );
}

/** Checks whether any open document has unsaved annotations. */
export function hasAnyUnsavedChanges(): boolean {
  return get(openDocs).some((d) => d.hasUnsavedChanges);
}
