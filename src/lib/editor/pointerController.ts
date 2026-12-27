/**
 * Mouse handling on the pages: drawing, erasing, selecting, moving and resizing.
 *
 * Two kinds of handlers work together. The overlay canvas of the current page reports to
 * `canvas*`, the frame around every page reports to `page*`. A press on the current page
 * reaches both, canvas first, because the event bubbles.
 */
import { tick } from "svelte";
import { get, writable, type Readable } from "svelte/store";
import { updateDocPage, type Annotation, type OpenDocument } from "../docStore";
import { newAnnotationId, snapshotPosition, translateFrom, type PositionSnapshot } from "./annotationOps";
import type { AutoScrollController } from "./autoScroll";
import { createDrawnAnnotation } from "./drawnAnnotation";
import {
  commitCurrentPage, getPageAnnotations, recordPage, storePageAnnotations, syncStyleFromSelection, type EditorContext,
} from "./editorContext";
import {
  findHitAnnotation, findHitResizeHandle, getAnnotationBounds, getDistanceToAnnotationEdge,
  type ResizeHandle, type ResizeHandleType,
} from "./geometry";
import { MAX_UNDO_DEPTH, snapshotAnnotations } from "./history";
import { getPageAtClientY, getPagePdfDims, getPagePos, getPageViewport, getSidebarPageAt, toPdfPoint } from "./pageDom";
import { applyResize, resizeBounds } from "./resize";
import { keepOnPage } from "./textLayout";
import type { Point, Rect } from "./types";

const ERASE_TOLERANCE = 16;
/** Distance from the edge of the view at which dragging starts to scroll. */
const EDGE_SCROLL_ZONE = 70;

/** The part of the pointer state that is visible on screen. */
export interface PointerState {
  dragging: boolean;
  resizing: boolean;
  resizeHandle: ResizeHandleType | null;
  hoverHandle: ResizeHandle | null;
  hoveringItem: boolean;
  /** Thumbnail under the cursor while dragging, i.e. the page to drop on. */
  dropPage: number | null;
  overCanvas: boolean;
  /** Brush preview of the precision and whiteout erasers, in canvas pixels. */
  eraserPos: Point | null;
  eraserDiameter: number;
}

export interface PointerHost {
  getContainer(): HTMLElement | null;
  autoScroll: Pick<AutoScrollController, "isActive" | "stop">;
  openTextInput(pos: Point, docId: string, page: number): void;
  /** Turns an open text input into an annotation. Does nothing when none is open. */
  commitTextInput(): void;
  transferSelected(page: number): void;
}

interface ResizeSession {
  start: Point;
  initial: Rect;
  before: Annotation[];
  changed: boolean;
}

interface DragSession {
  startClientX: number;
  startClientY: number;
  sourcePage: number;
  snapshots: PositionSnapshot[];
  /** Every page the items were on, as it was before. Becomes undo steps. */
  before: Map<number, Annotation[]>;
  moved: boolean;
}

export function createPointerController(ctx: EditorContext, host: PointerHost) {
  const { tools, selectedIds, surface } = ctx;

  let ui: PointerState = {
    dragging: false,
    resizing: false,
    resizeHandle: null,
    hoverHandle: null,
    hoveringItem: false,
    dropPage: null,
    overCanvas: false,
    eraserPos: null,
    eraserDiameter: 24,
  };
  const store = writable(ui);
  const state: Readable<PointerState> = { subscribe: store.subscribe };

  /** Publishes changes only: mouse moves are frequent and usually change nothing. */
  function show(patch: Partial<PointerState>) {
    const keys = Object.keys(patch) as (keyof PointerState)[];
    if (keys.every((k) => ui[k] === patch[k])) return;
    ui = { ...ui, ...patch };
    store.set(ui);
  }

  let isPointerDown = false;
  let start: Point = { x: 0, y: 0 };
  let current: Point = { x: 0, y: 0 };
  let strokePoints: Point[] = [];
  let erasedInStroke = false;
  let resize: ResizeSession | null = null;
  let drag: DragSession | null = null;
  let lastPick: MouseEvent | null = null;

  const tool = () => get(tools).tool;
  const selection = () => get(selectedIds);

  function listenOnWindow() {
    window.addEventListener("mousemove", windowMouseMove, { passive: false });
    window.addEventListener("mouseup", windowMouseUp, { passive: false });
  }

  function stopListening() {
    window.removeEventListener("mousemove", windowMouseMove);
    window.removeEventListener("mouseup", windowMouseUp);
  }

  function switchPage(doc: OpenDocument, page: number) {
    host.commitTextInput();
    doc.currentPage = page;
    updateDocPage(doc.id, page);
  }

  // --- Selecting, moving, resizing ---------------------------------------------------------

  /** Resize handle under `pos`, if exactly one annotation is selected. */
  function handleAt(doc: OpenDocument, pos: Point, skipLocked: boolean) {
    const ids = selection();
    if (ids.length !== 1) return null;
    const item = getPageAnnotations(doc, doc.currentPage).find((a) => a.id === ids[0]);
    if (!item || (skipLocked && item.locked)) return null;
    const bounds = getAnnotationBounds(item);
    const handle = bounds && findHitResizeHandle(pos, bounds, doc.scale);
    return handle ? { handle, bounds } : null;
  }

  function startResize(doc: OpenDocument, pos: Point, handle: ResizeHandle, bounds: Rect) {
    resize = {
      start: { ...pos },
      initial: { ...bounds },
      before: snapshotAnnotations(getPageAnnotations(doc, doc.currentPage)),
      changed: false,
    };
    show({ resizing: true, resizeHandle: handle.type });
    listenOnWindow();
  }

  function resizeTo(doc: OpenDocument, pos: Point, id: string, session: ResizeSession) {
    const dx = pos.x - session.start.x;
    const dy = pos.y - session.start.y;
    if (dx !== 0 || dy !== 0) session.changed = true;

    const list = getPageAnnotations(doc, doc.currentPage);
    const item = list.find((a) => a.id === id);
    if (!item || !ui.resizeHandle) return;
    const next = resizeBounds(ui.resizeHandle, session.initial, dx, dy);
    applyResize(item, session.before.find((a) => a.id === id), session.initial, next);
    surface.redraw(list);
  }

  /** Selects or, with Ctrl, toggles the clicked annotation. */
  function pick(e: MouseEvent, clicked: Annotation) {
    // A press on the overlay canvas reaches the page frame below it as well.
    if (e === lastPick) return;
    lastPick = e;
    const ids = selection();
    if (e.ctrlKey || e.metaKey) {
      selectedIds.set(ids.includes(clicked.id) ? ids.filter((id) => id !== clicked.id) : [...ids, clicked.id]);
    } else if (!ids.includes(clicked.id)) {
      // A click inside a group keeps the group, so that it can be dragged as a whole.
      selectedIds.set([clicked.id]);
    }
  }

  function startDrag(e: MouseEvent, doc: OpenDocument, sourcePage: number) {
    const ids = selection();
    if (ids.length === 0) return;
    isPointerDown = true;
    drag = {
      startClientX: e.clientX,
      startClientY: e.clientY,
      sourcePage,
      snapshots: getPageAnnotations(doc, sourcePage).filter((a) => ids.includes(a.id)).map(snapshotPosition),
      before: new Map([[sourcePage, snapshotAnnotations(getPageAnnotations(doc, sourcePage))]]),
      moved: false,
    };
    show({ dragging: true });
    listenOnWindow();
  }

  /** Places the dragged items under the cursor and hands them over to `targetPage` when it changed. */
  function dragTo(clientX: number, clientY: number, targetPage: number) {
    const doc = ctx.getDoc();
    if (!doc || !drag || drag.snapshots.length === 0) return;
    const sourceRect = getPageViewport(drag.sourcePage)?.getBoundingClientRect();
    const targetRect = getPageViewport(targetPage)?.getBoundingClientRect();
    if (!sourceRect || !targetRect) return;

    const targetDims = getPagePdfDims(targetPage);
    const scaleX = targetDims.width / Math.max(1, targetRect.width);
    const scaleY = targetDims.height / Math.max(1, targetRect.height);
    const shiftX = (clientX - drag.startClientX) * scaleX + (sourceRect.left - targetRect.left) * scaleX;
    const shiftY = (clientY - drag.startClientY) * scaleY + (sourceRect.top - targetRect.top) * scaleY;
    if (!drag.moved && shiftX === 0 && shiftY === 0) return;
    drag.moved = true;

    if (targetPage !== doc.currentPage) {
      if (!drag.before.has(targetPage)) {
        drag.before.set(targetPage, snapshotAnnotations(getPageAnnotations(doc, targetPage)));
      }
      const ids = selection();
      const prevPage = doc.currentPage;
      const prevList = getPageAnnotations(doc, prevPage);
      const moving = prevList.filter((a) => ids.includes(a.id));
      storePageAnnotations(doc, prevPage, prevList.filter((a) => !ids.includes(a.id)));
      storePageAnnotations(doc, targetPage, [...getPageAnnotations(doc, targetPage), ...moving]);
      doc.currentPage = targetPage;
      updateDocPage(doc.id, targetPage);
      ctx.onPageEdited(prevPage);
      ctx.onPageEdited(targetPage);
    }

    const list = getPageAnnotations(doc, doc.currentPage);
    for (const snap of drag.snapshots) {
      const item = list.find((a) => a.id === snap.id);
      if (item) translateFrom(item, snap, shiftX, shiftY);
    }
    const moved = new Set(drag.snapshots.map((snap) => snap.id));
    keepOnPage(list.filter((a) => moved.has(a.id)), targetDims);
    storePageAnnotations(doc, doc.currentPage, list);
    surface.redraw(list);
  }

  /** Ends a drag that did not go to the sidebar. A mere click changes nothing. */
  function finishDrag(doc: OpenDocument) {
    if (drag?.moved) {
      for (const [page, annotations] of drag.before) {
        ctx.history.record(doc.id, { page, annotations }, MAX_UNDO_DEPTH);
      }
      commitCurrentPage(ctx, doc, getPageAnnotations(doc, doc.currentPage));
    } else {
      surface.redraw();
    }
    drag = null;
    show({ dragging: false });
  }

  // --- Page frames -------------------------------------------------------------------------

  /** Updates cursor feedback of the select tool. */
  function pageMouseMove(page: number, e: MouseEvent) {
    const doc = ctx.getDoc();
    if (tool() !== "select" || !doc || isPointerDown) return;
    const pos = getPagePos(e, page);
    if (!pos) return;

    const hit = page === doc.currentPage ? handleAt(doc, pos, true) : null;
    if (hit) show({ hoverHandle: hit.handle, hoveringItem: false });
    else show({ hoverHandle: null, hoveringItem: findHitAnnotation(pos, getPageAnnotations(doc, page)) !== null });
  }

  async function pageMouseDown(page: number, e: MouseEvent) {
    const doc = ctx.getDoc();
    if (!doc || e.button !== 0) return;

    if (host.autoScroll.isActive()) {
      e.preventDefault();
      e.stopPropagation();
      host.autoScroll.stop();
      return;
    }

    if (tool() !== "select") {
      if (page === doc.currentPage) return;
      host.commitTextInput();
      selectedIds.set([]);
      doc.currentPage = page;
      updateDocPage(doc.id, page);
      // Start drawing right away once the overlay has moved to this page.
      await tick();
      if (surface.canvas) canvasMouseDown(e);
      return;
    }

    const pos = getPagePos(e, page);
    if (!pos) return;
    const pageList = getPageAnnotations(doc, page);

    const hit = page === doc.currentPage ? handleAt(doc, pos, true) : null;
    if (hit) {
      startResize(doc, pos, hit.handle, hit.bounds);
      return;
    }

    const clicked = findHitAnnotation(pos, pageList);
    if (!clicked) {
      if (!e.ctrlKey && !e.metaKey) selectedIds.set([]);
      show({ hoveringItem: false, hoverHandle: null });
      if (page !== doc.currentPage) switchPage(doc, page);
      surface.redraw();
      return;
    }

    if (page !== doc.currentPage) switchPage(doc, page);
    pick(e, clicked);
    const ids = selection();
    if (ids.length > 0) syncStyleFromSelection(ctx);
    // Locked annotations (text markup) can be selected but never moved.
    const canDrag = ids.length > 0 && !ids.some((id) => pageList.find((a) => a.id === id)?.locked);
    if (canDrag) startDrag(e, doc, page);
    else show({ dragging: false });
    surface.redraw();
  }

  // --- Overlay canvas of the current page --------------------------------------------------

  function canvasMouseDown(e: MouseEvent) {
    if (e.button !== 0) return;
    if (host.autoScroll.isActive()) {
      e.preventDefault();
      e.stopPropagation();
      host.autoScroll.stop();
      return;
    }
    const doc = ctx.getDoc();
    if (!doc || !surface.canvas) return;
    const pos = toPdfPoint(e, surface.canvas, doc.currentPage);
    isPointerDown = true;
    start = pos;
    current = pos;

    switch (tool()) {
      case "select":
        pressSelect(e, doc, pos);
        break;
      case "text":
        // The default action would take the focus away from the new input.
        e.preventDefault();
        host.commitTextInput();
        host.openTextInput(pos, doc.id, doc.currentPage);
        break;
      case "eraser":
        if (get(tools).eraserMode === "object") {
          erasedInStroke = false;
          eraseObjectAt(doc, pos);
        } else {
          strokePoints = [{ ...pos }];
        }
        break;
      case "pen":
      case "highlighter":
        strokePoints = [{ ...pos }];
        break;
    }
  }

  function pressSelect(e: MouseEvent, doc: OpenDocument, pos: Point) {
    const pageList = getPageAnnotations(doc, doc.currentPage);
    const hit = handleAt(doc, pos, false);
    if (hit) {
      startResize(doc, pos, hit.handle, hit.bounds);
      return;
    }

    const clicked = findHitAnnotation(pos, pageList);
    if (clicked) pick(e, clicked);
    else if (!e.ctrlKey && !e.metaKey) selectedIds.set([]);

    if (clicked && selection().length > 0) {
      syncStyleFromSelection(ctx);
      startDrag(e, doc, doc.currentPage);
    } else {
      show({ dragging: false });
    }
    surface.redraw(pageList);
  }

  function canvasMouseMove(e: MouseEvent) {
    const doc = ctx.getDoc();
    if (!doc || !surface.canvas) return;
    const settings = get(tools);
    const pos = toPdfPoint(e, surface.canvas, doc.currentPage);

    show({ overCanvas: true });
    if (settings.tool === "eraser" && settings.eraserMode !== "object") {
      const rect = surface.canvas.getBoundingClientRect();
      show({
        eraserPos: { x: e.clientX - rect.left, y: e.clientY - rect.top },
        eraserDiameter: Math.max(6, settings.eraserSize),
      });
    }

    if (settings.tool === "select" && !isPointerDown) {
      pageMouseMove(doc.currentPage, e);
      return;
    }
    if (!isPointerDown) return;
    current = pos;

    const ids = selection();
    if (resize && ids.length === 1) {
      resizeTo(doc, pos, ids[0], resize);
      return;
    }
    // Dragging is done by the window handler, which receives this event next.
    if (ui.dragging && ids.length > 0) return;

    switch (settings.tool) {
      case "eraser":
        if (settings.eraserMode === "object") {
          eraseObjectAt(doc, pos);
          return;
        }
      // falls through: the other erasers draw a stroke
      case "pen":
      case "highlighter":
        strokePoints.push({ ...pos });
        drawDraft();
        break;
      case "rect":
      case "circle":
      case "arrow":
      case "line":
      case "redact":
        drawDraft();
        break;
    }
  }

  function drawDraft() {
    surface.redrawWithDraft({ settings: get(tools), start, current, points: strokePoints });
  }

  function canvasMouseUp(e: MouseEvent) {
    const doc = ctx.getDoc();
    if (!isPointerDown || !doc) return;
    isPointerDown = false;

    if (ui.resizing) {
      if (resize?.changed) {
        ctx.history.record(doc.id, { page: doc.currentPage, annotations: resize.before });
      }
      resize = null;
      show({ resizing: false, resizeHandle: null });
      commitCurrentPage(ctx, doc, getPageAnnotations(doc, doc.currentPage));
      return;
    }

    if (ui.dragging) {
      finishDrag(doc);
      return;
    }

    if (!surface.canvas) return;
    const end = toPdfPoint(e, surface.canvas, doc.currentPage);
    const settings = get(tools);
    const created = createDrawnAnnotation(settings, { start, end, points: strokePoints }, doc.scale);
    strokePoints = [];
    erasedInStroke = false;

    if (created) {
      recordPage(ctx, doc, doc.currentPage);
      const list = [...getPageAnnotations(doc, doc.currentPage), { id: newAnnotationId(), ...created }];
      commitCurrentPage(ctx, doc, list);
    } else {
      if (settings.tool === "eraser") ctx.onPageEdited(doc.currentPage);
      surface.redraw([...getPageAnnotations(doc, doc.currentPage)]);
    }
  }

  /** Removes the annotation nearest to `pos`. One press is one undo step, however many it removes. */
  function eraseObjectAt(doc: OpenDocument, pos: Point) {
    const list = getPageAnnotations(doc, doc.currentPage);
    let target: Annotation | null = null;
    let minDistance = ERASE_TOLERANCE;
    for (let i = list.length - 1; i >= 0; i--) {
      const dist = getDistanceToAnnotationEdge(list[i], pos.x, pos.y);
      if (dist <= minDistance) {
        minDistance = dist;
        target = list[i];
      }
    }
    if (!target) return;

    if (!erasedInStroke) {
      recordPage(ctx, doc, doc.currentPage);
      erasedInStroke = true;
    }
    const { id } = target;
    if (selection().includes(id)) selectedIds.set(selection().filter((s) => s !== id));
    commitCurrentPage(ctx, doc, list.filter((a) => a.id !== id));
  }

  function canvasMouseLeave(e: MouseEvent) {
    show({ overCanvas: false });
    if (isPointerDown && !ui.dragging && !ui.resizing) canvasMouseUp(e);
  }

  // --- Window, while something is being dragged or resized ---------------------------------

  function windowMouseMove(e: MouseEvent) {
    const doc = ctx.getDoc();
    if (!isPointerDown || !doc) return;
    if (ui.resizing) {
      canvasMouseMove(e);
      return;
    }
    if (!ui.dragging || selection().length === 0) return;

    const dropPage = getSidebarPageAt(e.clientX, e.clientY, doc.pageCount);
    show({ dropPage });
    if (dropPage) return;

    const container = host.getContainer();
    if (container) {
      const rect = container.getBoundingClientRect();
      const toTop = e.clientY - rect.top;
      const toBottom = rect.bottom - e.clientY;
      if (toTop > 0 && toTop < EDGE_SCROLL_ZONE) {
        container.scrollTop -= Math.max(5, (EDGE_SCROLL_ZONE - toTop) / 3);
      } else if (toBottom > 0 && toBottom < EDGE_SCROLL_ZONE) {
        container.scrollTop += Math.max(5, (EDGE_SCROLL_ZONE - toBottom) / 3);
      }
    }
    dragToCursor(e, doc);
  }

  function dragToCursor(e: MouseEvent, doc: OpenDocument) {
    dragTo(e.clientX, e.clientY, getPageAtClientY(e.clientY, doc.pageCount) || doc.currentPage);
  }

  function windowMouseUp(e: MouseEvent) {
    stopListening();
    const doc = ctx.getDoc();

    if (ui.dragging && selection().length > 0 && doc) {
      const { dropPage } = ui;
      show({ dropPage: null });
      isPointerDown = false;
      if (dropPage && dropPage !== doc.currentPage) {
        // Undo should lead back to where the items were, not to the edge they left the page at.
        if (drag?.sourcePage === doc.currentPage) {
          const list = getPageAnnotations(doc, doc.currentPage);
          for (const snap of drag.snapshots) {
            const item = list.find((a) => a.id === snap.id);
            if (item) translateFrom(item, snap, 0, 0);
          }
        }
        drag = null;
        show({ dragging: false });
        host.transferSelected(dropPage);
      } else {
        finishDrag(doc);
      }
      return;
    }
    canvasMouseUp(e);
  }

  return {
    state,
    pageMouseMove,
    pageMouseDown,
    canvasMouseDown,
    canvasMouseMove,
    canvasMouseUp,
    canvasMouseLeave,
    canvasMouseEnter: () => show({ overCanvas: true }),
    /** Wheel during a drag: scrolls the pages and keeps the items under the cursor. */
    dragWheel(e: WheelEvent) {
      const doc = ctx.getDoc();
      const container = host.getContainer();
      if (!ui.dragging || !doc || !container) return;
      container.scrollTop += e.deltaY * 0.8;
      dragToCursor(e, doc);
    },
    /** Called by the thumbnails while items are dragged over them. */
    setDropPage(page: number | null) {
      if (page === null || selection().length > 0) show({ dropPage: page });
    },
    destroy: stopListening,
  };
}

export type PointerController = ReturnType<typeof createPointerController>;
