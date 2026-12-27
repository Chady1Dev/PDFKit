import { get, type Readable } from "svelte/store";
import type { Annotation, OpenDocument } from "../docStore";
import { drawDraft, drawOverlay, type DraftStroke } from "./overlayRenderer";
import { getPagePdfDims } from "./pageDom";
import type { SearchHighlight, Size, ToolMode, ToolSettings } from "./types";

export interface OverlaySurfaceHost {
  getDoc(): OpenDocument | null;
  getSearchMatch(): SearchHighlight | null;
  tools: Readable<ToolSettings>;
  selectedIds: Readable<string[]>;
}

/**
 * Parameters of the canvas action. Besides the sizes it lists everything whose change
 * has to trigger a redraw, even where the drawing code reads the value itself.
 */
export interface OverlayCanvasParams {
  width: number;
  height: number;
  pdfWidth: number;
  pdfHeight: number;
  docId: string;
  page: number;
  scale: number;
  annotations: Annotation[];
  selectedIds: string[];
  searchMatch: SearchHighlight | null;
  tool: ToolMode;
}

/** The overlay canvas of the current page. The canvas element changes with the page. */
export class OverlaySurface {
  canvas: HTMLCanvasElement | null = null;
  private ctx: CanvasRenderingContext2D | null = null;

  constructor(private host: OverlaySurfaceHost) {}

  /** Redraws the current page. `list` skips the wait for the store when the caller just changed it. */
  redraw(list?: Annotation[], pageSize?: Size, canvas: HTMLCanvasElement | null = this.canvas) {
    const doc = this.host.getDoc();
    if (!canvas || !doc) return;
    this.ctx = canvas.getContext("2d");
    if (!this.ctx) return;

    const match = this.host.getSearchMatch();
    drawOverlay(
      this.ctx,
      {
        annotations: list || doc.annotations?.[doc.currentPage] || [],
        pageSize: pageSize || getPagePdfDims(doc.currentPage),
        scale: doc.scale,
        selectedIds: get(this.host.tools).tool === "select" ? get(this.host.selectedIds) : [],
        searchMatch: match && match.page === doc.currentPage ? match : null,
      },
      () => this.redraw(list, pageSize, canvas)
    );
  }

  /** Redraws the page with an unfinished stroke or shape on top. */
  redrawWithDraft(draft: DraftStroke) {
    this.redraw();
    const doc = this.host.getDoc();
    if (!this.ctx || !this.canvas || !doc) return;
    drawDraft(this.ctx, getPagePdfDims(doc.currentPage), doc.scale, draft);
  }

  /** Svelte action: adopts the canvas, keeps its pixel size in step with zoom and redraws. */
  attach = (node: HTMLCanvasElement, params: OverlayCanvasParams) => {
    const apply = (p: OverlayCanvasParams) => {
      this.canvas = node;
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const targetW = Math.max(1, Math.round(p.width * dpr));
      const targetH = Math.max(1, Math.round(p.height * dpr));
      if (node.width !== targetW || node.height !== targetH) {
        node.width = targetW;
        node.height = targetH;
      }
      this.redraw(p.annotations, { width: p.pdfWidth, height: p.pdfHeight }, node);
    };
    apply(params);
    return {
      update: apply,
      destroy: () => {
        // The next page may have attached its canvas already.
        if (this.canvas === node) this.canvas = null;
      },
    };
  };
}
