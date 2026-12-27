/** Commands that change the annotations of the current page. */
import { get } from "svelte/store";
import { openDocs, updateDocPage, type Annotation } from "../docStore";
import { msg, tr } from "../i18n";
import { pushToast } from "../stores";
import { applyStyleUpdates, centerOnPage, copyAnnotation, newAnnotationId, pasteCopy, type StyleUpdates } from "./annotationOps";
import {
  commitCurrentPage, getPageAnnotations, recordPage, storePageAnnotations, syncStyleFromSelection, type EditorContext,
} from "./editorContext";
import { snapshotAnnotations, type HistoryEntry } from "./history";
import { getPagePdfDims } from "./pageDom";
import { layoutText } from "./textLayout";
import { opacityFactor, type Point } from "./types";
import { watermarkEntry } from "./watermark";

const messages = {
  copied: (n: number) => tr("{n} nesne kopyalandı (Ctrl+V ile çoğaltın)", { n }),
  pasted: (n: number) => tr("{n} nesne çoğaltıldı", { n }),
  movedToPage: (page: number) => tr("Nesneler {page}. sayfanın ortasına taşındı", { page }),
  signatureAdded: msg("İmza eklendi. Sürükleyerek dilediğiniz yere taşıyabilirsiniz."),
};

const PASTE_OFFSET = 24;
const SIGNATURE_WIDTH = 150;

export interface AnnotationActionsHost {
  /** Opens a page but keeps the selection. */
  goToPageKeepingSelection(page: number, direction: "down" | "up"): void;
  /** Handles undo and redo entries that restore the document itself. */
  restoreWatermark(entry: HistoryEntry, direction: "undo" | "redo"): void;
}

export function createAnnotationActions(ctx: EditorContext, host: AnnotationActionsHost) {
  let clipboard: Annotation[] = [];
  let pasteCount = 1;

  /** Applies style changes to the selection. Does nothing without one. */
  function updateSelectedStyle(updates: StyleUpdates) {
    const doc = ctx.getDoc();
    const ids = get(ctx.selectedIds);
    if (!doc || ids.length === 0) return;
    const list = getPageAnnotations(doc, doc.currentPage);
    recordPage(ctx, doc, doc.currentPage);
    if (!applyStyleUpdates(list, ids, updates)) return;
    if (updates.fontSize !== undefined) {
      const page = getPagePdfDims(doc.currentPage);
      for (const item of list) {
        if (item.type !== "text" || !ids.includes(item.id) || !item.text) continue;
        Object.assign(item, layoutText(item.text, updates.fontSize, { x: item.x ?? 0, y: item.y ?? 0 }, page));
      }
    }
    commitCurrentPage(ctx, doc, list);
  }

  function copySelected() {
    const doc = ctx.getDoc();
    const ids = get(ctx.selectedIds);
    if (!doc || ids.length === 0) return;
    const selected = getPageAnnotations(doc, doc.currentPage).filter((a) => ids.includes(a.id));
    if (selected.length === 0) return;

    clipboard = selected.map(copyAnnotation);
    pasteCount = 1;
    pushToast(messages.copied(clipboard.length), "info");
  }

  function paste() {
    const doc = ctx.getDoc();
    if (!doc || clipboard.length === 0) return;
    recordPage(ctx, doc, doc.currentPage);

    const pageSize = getPagePdfDims(doc.currentPage);
    const pasted = clipboard.map((orig) => pasteCopy(orig, PASTE_OFFSET * pasteCount, pageSize));
    const list = [...getPageAnnotations(doc, doc.currentPage), ...pasted];
    doc.annotations[doc.currentPage] = list;

    ctx.selectedIds.set(pasted.map((a) => a.id));
    syncStyleFromSelection(ctx);
    commitCurrentPage(ctx, doc, list);

    pasteCount++;
    pushToast(messages.pasted(pasted.length), "success");
  }

  /** Moves the selection to the middle of another page and opens that page. */
  function transferSelected(targetPage: number) {
    const doc = ctx.getDoc();
    const ids = get(ctx.selectedIds);
    if (!doc || ids.length === 0 || targetPage === doc.currentPage) return;
    if (targetPage < 1 || targetPage > doc.pageCount) return;

    const sourcePage = doc.currentPage;
    const sourceList = getPageAnnotations(doc, sourcePage);
    const items = sourceList.filter((a) => ids.includes(a.id));
    if (items.length === 0) return;

    recordPage(ctx, doc, sourcePage);
    storePageAnnotations(doc, sourcePage, sourceList.filter((a) => !ids.includes(a.id)));
    ctx.onPageEdited(sourcePage);

    centerOnPage(items, getPagePdfDims(targetPage));

    recordPage(ctx, doc, targetPage);
    storePageAnnotations(doc, targetPage, [...getPageAnnotations(doc, targetPage), ...items]);

    host.goToPageKeepingSelection(targetPage, targetPage > sourcePage ? "down" : "up");
    ctx.selectedIds.set(items.map((a) => a.id));
    syncStyleFromSelection(ctx);
    ctx.onPageEdited(targetPage);
    pushToast(messages.movedToPage(targetPage), "info");
  }

  function deleteSelected() {
    const doc = ctx.getDoc();
    const ids = get(ctx.selectedIds);
    if (!doc || ids.length === 0) return;
    recordPage(ctx, doc, doc.currentPage);
    const remaining = getPageAnnotations(doc, doc.currentPage).filter((a) => !ids.includes(a.id));
    ctx.selectedIds.set([]);
    commitCurrentPage(ctx, doc, remaining);
  }

  function clearPage() {
    const doc = ctx.getDoc();
    if (!doc || getPageAnnotations(doc, doc.currentPage).length === 0) return;
    recordPage(ctx, doc, doc.currentPage);
    ctx.selectedIds.set([]);
    commitCurrentPage(ctx, doc, []);
  }

  /** Adds a text annotation with the current text style. The document may be in another tab by now. */
  function addText(rawText: string, pos: Point, docId: string, page: number) {
    const doc = get(openDocs).find((d) => d.id === docId);
    const text = rawText.trim();
    if (!doc || !text) return;
    const { fontSize, color, opacity } = get(ctx.tools);
    recordPage(ctx, doc, page);
    storePageAnnotations(doc, page, [
      ...getPageAnnotations(doc, page),
      {
        id: newAnnotationId(),
        type: "text",
        ...layoutText(text, fontSize, pos, getPagePdfDims(page)),
        fontSize,
        color,
        opacity: opacityFactor(opacity),
      },
    ]);
    const shown = ctx.getDoc();
    if (shown?.id !== docId) return;
    ctx.onPageEdited(page);
    if (shown.currentPage === page) ctx.surface.redraw(getPageAnnotations(doc, page));
  }

  /** Puts a signature image in the middle of the page and selects it. */
  function addSignature(dataUrl: string) {
    if (!ctx.getDoc()) return;
    const img = new Image();
    img.onload = () => {
      const doc = ctx.getDoc();
      if (!doc) return;
      recordPage(ctx, doc, doc.currentPage);
      const w = SIGNATURE_WIDTH;
      const h = w / (img.width / img.height);
      const page = getPagePdfDims(doc.currentPage);
      const item: Annotation = {
        id: newAnnotationId(),
        type: "image",
        x: page.width / 2 - w / 2,
        y: page.height / 2 - h / 2,
        width: w,
        height: h,
        imageData: dataUrl,
        imageEl: img,
      };
      ctx.selectedIds.set([item.id]);
      ctx.tools.update((t) => ({ ...t, tool: "select" }));
      commitCurrentPage(ctx, doc, [...getPageAnnotations(doc, doc.currentPage), item]);
      pushToast(messages.signatureAdded, "info");
    };
    img.src = dataUrl;
  }

  function step(direction: "undo" | "redo") {
    const doc = ctx.getDoc();
    if (!doc) return;
    const entry = ctx.history[direction](doc.id, (e) =>
      e.type === "watermark"
        ? watermarkEntry(doc)
        : { page: e.page, annotations: snapshotAnnotations(getPageAnnotations(doc, e.page)), type: "annotations" }
    );
    if (!entry) return;

    if (entry.type === "watermark") {
      host.restoreWatermark(entry, direction);
      return;
    }

    storePageAnnotations(doc, entry.page, entry.annotations);
    ctx.selectedIds.set([]);
    ctx.onPageEdited(entry.page);
    if (doc.currentPage !== entry.page) updateDocPage(doc.id, entry.page);
    else ctx.surface.redraw(entry.annotations);
  }

  return {
    updateSelectedStyle,
    copySelected,
    paste,
    hasClipboard: () => clipboard.length > 0,
    /** The next paste starts again next to the original. */
    resetPasteOffset: () => { pasteCount = 1; },
    transferSelected,
    deleteSelected,
    clearPage,
    addText,
    addSignature,
    undo: () => step("undo"),
    redo: () => step("redo"),
  };
}
