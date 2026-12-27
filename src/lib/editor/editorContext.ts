/** The state that the editor's controllers really share. One instance per mounted editor. */
import { get, writable, type Writable } from "svelte/store";
import { setPageAnnotations, type Annotation, type OpenDocument } from "../docStore";
import { DocumentHistory, MAX_UNDO_DEPTH, snapshotAnnotations } from "./history";
import { OverlaySurface } from "./overlaySurface";
import { defaultToolSettings, type SearchHighlight, type ToolSettings } from "./types";

export interface EditorContextHost {
  /**
   * The document shown now. The store replaces document objects on every change,
   * so call this again after an `await` instead of keeping the result.
   */
  getDoc(): OpenDocument | null;
  getSearchMatch(): SearchHighlight | null;
  /** Asks the sidebar to redraw the thumbnail of a page. */
  onPageEdited(page: number): void;
}

export interface EditorContext extends EditorContextHost {
  tools: Writable<ToolSettings>;
  /** Selected annotations of the current page, in the order they were picked. */
  selectedIds: Writable<string[]>;
  history: DocumentHistory;
  surface: OverlaySurface;
}

export function createEditorContext(host: EditorContextHost): EditorContext {
  const tools = writable<ToolSettings>({ ...defaultToolSettings });
  const selectedIds = writable<string[]>([]);
  return {
    ...host,
    tools,
    selectedIds,
    history: new DocumentHistory(),
    surface: new OverlaySurface({ ...host, tools, selectedIds }),
  };
}

export function getPageAnnotations(doc: OpenDocument, page: number): Annotation[] {
  return doc.annotations[page] || [];
}

/**
 * Stores the annotations of a page. The object in hand is updated too, because the
 * view only sees the new store value after its next update.
 */
export function storePageAnnotations(doc: OpenDocument, page: number, list: Annotation[]) {
  doc.annotations[page] = list;
  setPageAnnotations(doc.id, page, list);
}

/** Remembers a page as it is now. Call this before changing it. */
export function recordPage(ctx: EditorContext, doc: OpenDocument, page: number) {
  const annotations = snapshotAnnotations(getPageAnnotations(doc, page));
  ctx.history.record(doc.id, { page, annotations }, MAX_UNDO_DEPTH);
}

/** Stores a changed page and refreshes everything that shows it. */
export function commitCurrentPage(ctx: EditorContext, doc: OpenDocument, list: Annotation[]) {
  storePageAnnotations(doc, doc.currentPage, list);
  ctx.onPageEdited(doc.currentPage);
  ctx.surface.redraw(list);
}

/** Copies the style of the last selected annotation into the toolbar. */
export function syncStyleFromSelection(ctx: EditorContext) {
  const doc = ctx.getDoc();
  const ids = get(ctx.selectedIds);
  if (!doc || ids.length === 0) return;
  const item = getPageAnnotations(doc, doc.currentPage).find((a) => a.id === ids[ids.length - 1]);
  if (!item) return;

  ctx.tools.update((t) => ({
    ...t,
    color: item.color || t.color,
    fillColor: item.fillColor || "transparent",
    strokeWidth: item.strokeWidth || t.strokeWidth,
    opacity: item.opacity !== undefined ? Math.round(item.opacity * 100) : 100,
    fontSize: item.fontSize || t.fontSize,
    styleTab: item.type !== "rect" && item.type !== "circle" ? "stroke" : t.styleTab,
  }));
}
