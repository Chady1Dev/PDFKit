/** Watermark removal with undo and redo. These steps replace the PDF itself, not annotations. */
import { tick } from "svelte";
import { cleanWatermarkBytes, openDocument } from "../api";
import { findDocument, updateDocument, type OpenDocument } from "../docStore";
import { msg, tr } from "../i18n";
import { openPdf } from "../pdf";
import { pushToast } from "../stores";
import { getPageAnnotations, type EditorContext } from "./editorContext";
import type { HistoryEntry } from "./history";

const messages = {
  removed: msg("Filigran kaldırıldı! Gerekirse 'Geri Al' (Ctrl+Z) ile eski haline döndürebilirsiniz."),
  removeFailed: (e: unknown) => tr("Filigran kaldırılamadı: {error}", { error: tr(String(e)) }),
  undone: msg("Filigran kaldırma işlemi geri alındı (orijinal filigran geri yüklendi)."),
  undoFailed: (e: unknown) => tr("Geri alınamadı: {error}", { error: tr(String(e)) }),
  redone: msg("Filigran kaldırma işlemi yinelendi."),
  redoFailed: (e: unknown) => tr("Yinelenemedi: {error}", { error: tr(String(e)) }),
};

/** History entry with everything that a watermark removal, or its undo, replaces. */
export function watermarkEntry(doc: OpenDocument): HistoryEntry {
  return {
    page: doc.currentPage,
    annotations: getPageAnnotations(doc, doc.currentPage).map((a) => ({ ...a })),
    type: "watermark",
    cleanPdfBytes: doc.cleanPdfBytes ? doc.cleanPdfBytes.slice(0) : null,
    wasUnsaved: doc.hasUnsavedChanges,
  };
}

/**
 * Swaps the PDF of a document. Without bytes the saved file is shown again. Everything goes by the
 * id, because the user may open another tab meanwhile. Resolves to false if the document is gone.
 */
async function reopen(docId: string, bytes: Uint8Array | null, hasUnsavedChanges: boolean): Promise<boolean> {
  const before = findDocument(docId);
  if (!before) return false;
  // Like when opening: protected files are kept decrypted, saved annotations are left out.
  const source = bytes ?? before.decryptedBytes ?? (await openDocument(before.path)).pdf;
  const handle = await openPdf(before.path, source);
  const previous = findDocument(docId)?.handle;
  if (!previous) {
    await handle.destroy();
    return false;
  }
  updateDocument(docId, { handle, cleanPdfBytes: bytes ?? undefined, hasUnsavedChanges });
  await tick();
  await previous.destroy();
  return true;
}

/** Removes the watermarks of the open document in memory. Resolves to false after a failure. */
export async function removeDocumentWatermark(ctx: EditorContext, onReplaced: () => void): Promise<boolean> {
  const before = ctx.getDoc();
  if (!before) return false;
  try {
    const entry = watermarkEntry(before);
    const cleanBytes = await cleanWatermarkBytes(before.path, before.cleanPdfBytes ?? before.decryptedBytes ?? null);
    if (!(await reopen(before.id, cleanBytes, true))) return false;
    ctx.history.record(before.id, entry);
    onReplaced();
    pushToast(messages.removed, "success");
    return true;
  } catch (e) {
    pushToast(messages.removeFailed(e), "error");
    return false;
  }
}

/** Undoes or repeats a watermark removal from its history entry. */
export async function restoreWatermark(
  ctx: EditorContext,
  entry: HistoryEntry,
  direction: "undo" | "redo",
  onReplaced: () => void
) {
  const docId = ctx.getDoc()?.id;
  if (!docId) return;
  try {
    const hasUnsavedChanges = direction === "undo" ? entry.wasUnsaved ?? false : true;
    if (!(await reopen(docId, entry.cleanPdfBytes ?? null, hasUnsavedChanges))) return;
    onReplaced();
    pushToast(direction === "undo" ? messages.undone : messages.redone, "info");
  } catch (e) {
    pushToast(direction === "undo" ? messages.undoFailed(e) : messages.redoFailed(e), "error");
  }
}
