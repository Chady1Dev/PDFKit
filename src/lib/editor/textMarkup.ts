/** Selecting PDF text with the mouse, copying it and turning it into markup annotations. */
import { get, writable, type Readable } from "svelte/store";
import type { Annotation, OpenDocument } from "../docStore";
import { msg } from "../i18n";
import { pushToast } from "../stores";
import { getPageAnnotations, recordPage, storePageAnnotations, type EditorContext } from "./editorContext";
import { getPagePdfDims, getPageViewport } from "./pageDom";
import type { Rect, TextMarkupAction } from "./types";

const messages: Record<TextMarkupAction | "copied", string> = {
  highlight: msg("Metin vurgulandı"),
  underline: msg("Metnin altı çizildi"),
  strikethrough: msg("Metnin üstü çizildi"),
  copied: msg("Metin kopyalandı"),
};

const HIGHLIGHT_COLOR = "rgba(250, 204, 21, 0.45)";
const LINE_COLOR = "#dc2626";

export interface TextSelection {
  text: string;
  /** Where the floating toolbar goes, in window coordinates. Null hides it. */
  rect: { left: number; top: number; width: number; height: number } | null;
}

const NO_SELECTION: TextSelection = { text: "", rect: null };

export interface TextMarkupController {
  selection: Readable<TextSelection>;
  handleSelectionChange(): void;
  apply(action: TextMarkupAction): void;
  copy(): Promise<void>;
}

export function createTextMarkup(ctx: EditorContext): TextMarkupController {
  const selection = writable<TextSelection>(NO_SELECTION);
  /** Taken from the first word, so that the toolbar does not jump while the selection grows. */
  let anchor: { left: number; top: number } | null = null;

  function clear() {
    anchor = null;
    if (get(selection) !== NO_SELECTION) selection.set(NO_SELECTION);
  }

  function handleSelectionChange() {
    const sel = window.getSelection();
    if (get(ctx.tools).tool !== "select" || !sel || sel.isCollapsed || !sel.toString().trim()) {
      clear();
      return;
    }
    const range = sel.getRangeAt(0);
    const rect = range.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    if (!anchor) {
      const first = range.getClientRects()[0] ?? rect;
      anchor = { left: first.left + Math.min(first.width / 2, 40), top: first.top - 8 };
    }
    selection.set({
      text: sel.toString().trim(),
      rect: { ...anchor, width: rect.width, height: rect.height },
    });
  }

  async function copy() {
    const { text } = get(selection);
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      pushToast(messages.copied, "success");
      clear();
    } catch {}
  }

  function apply(action: TextMarkupAction) {
    const sel = window.getSelection();
    const doc = ctx.getDoc();
    if (!sel || sel.isCollapsed || !doc) return;
    const range = sel.getRangeAt(0);
    const clientRects = Array.from(range.getClientRects());
    if (clientRects.length === 0) return;

    const page = pageOfRange(range, doc);
    const pageRect = (getPageViewport(page) || ctx.surface.canvas)?.getBoundingClientRect();
    if (!pageRect) return;

    recordPage(ctx, doc, page);
    const rects = toPageRects(clientRects, pageRect, page);
    if (rects.length === 0) return;

    const list = [...getPageAnnotations(doc, page), createMarkup(action, rects, get(ctx.tools).color)];
    storePageAnnotations(doc, page, list);
    ctx.onPageEdited(page);
    if (page === doc.currentPage) ctx.surface.redraw(list);
    sel.removeAllRanges();
    clear();
    pushToast(messages[action], "success");
  }

  return { selection, handleSelectionChange, apply, copy };
}

function pageOfRange(range: Range, doc: OpenDocument): number {
  const startNode = range.startContainer;
  const pageEl = (startNode instanceof Element ? startNode : startNode.parentElement)?.closest("[data-page]");
  return pageEl ? Number(pageEl.getAttribute("data-page")) : doc.currentPage;
}

/** Converts window rectangles into PDF points and drops empty ones. */
function toPageRects(clientRects: DOMRect[], pageRect: DOMRect, page: number): Rect[] {
  const dims = getPagePdfDims(page);
  const scaleX = dims.width / Math.max(1, pageRect.width);
  const scaleY = dims.height / Math.max(1, pageRect.height);
  return clientRects
    .map((r) => ({
      x: (r.left - pageRect.left) * scaleX,
      y: (r.top - pageRect.top) * scaleY,
      width: r.width * scaleX,
      height: r.height * scaleY,
    }))
    .filter((r) => r.width > 0 && r.height > 0);
}

function createMarkup(action: TextMarkupAction, rects: Rect[], currentColor: string): Annotation {
  const minX = Math.min(...rects.map((r) => r.x));
  const minY = Math.min(...rects.map((r) => r.y));
  const maxX = Math.max(...rects.map((r) => r.x + r.width));
  const maxY = Math.max(...rects.map((r) => r.y + r.height));
  const id = `ann_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
  const area = {
    rects,
    locked: true,
    x: minX,
    y: minY,
    width: maxX - minX,
    height: maxY - minY,
  };

  if (action === "highlight") {
    // Toolbar colours are opaque and would hide the text, so only translucent ones are taken over.
    const color = currentColor?.startsWith("rgba") ? currentColor : HIGHLIGHT_COLOR;
    return { id, type: "highlighter", ...area, color, fillColor: color, opacity: 0.85 };
  }
  return {
    id,
    type: action === "underline" ? "underline" : "strike",
    ...area,
    color: currentColor && currentColor !== "transparent" ? currentColor : LINE_COLOR,
    strokeWidth: 2,
    opacity: 1,
  };
}
