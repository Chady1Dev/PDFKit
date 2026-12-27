import type { ResizeHandle, ResizeHandleType } from "./geometry";
import type { AutoScrollState } from "./autoScroll";
import type { ToolSettings } from "./types";

const RESIZE_CURSORS: Record<ResizeHandleType, string> = {
  nw: "nwse-resize",
  n: "ns-resize",
  ne: "nesw-resize",
  e: "ew-resize",
  se: "nwse-resize",
  s: "ns-resize",
  sw: "nesw-resize",
  w: "ew-resize",
};

export interface PointerCursorState {
  dragging: boolean;
  resizing: boolean;
  resizeHandle: ResizeHandleType | null;
  hoverHandle: ResizeHandle | null;
  hoveringItem: boolean;
}

function autoScrollCursor(s: AutoScrollState): string {
  if (s.dirUp && s.dirLeft) return "nw-resize";
  if (s.dirUp && s.dirRight) return "ne-resize";
  if (s.dirDown && s.dirLeft) return "sw-resize";
  if (s.dirDown && s.dirRight) return "se-resize";
  if (s.dirUp) return "n-resize";
  if (s.dirDown) return "s-resize";
  if (s.dirLeft) return "w-resize";
  if (s.dirRight) return "e-resize";
  return "all-scroll";
}

export function computeCanvasCursor(scroll: AutoScrollState, tools: ToolSettings, pointer: PointerCursorState): string {
  if (scroll.active) return autoScrollCursor(scroll);
  if (tools.tool === "select") {
    if (pointer.resizing && pointer.resizeHandle) return RESIZE_CURSORS[pointer.resizeHandle];
    if (pointer.hoverHandle) return pointer.hoverHandle.cursor;
    if (pointer.dragging) return "grabbing";
    if (pointer.hoveringItem) return "move";
    return "default";
  }
  // Precision and whiteout show their own round brush preview instead of a cursor.
  if (tools.tool === "eraser") return tools.eraserMode === "object" ? "crosshair" : "none";
  if (tools.tool === "text") return "text";
  return "crosshair";
}
