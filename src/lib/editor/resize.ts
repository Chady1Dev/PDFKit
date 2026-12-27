/** Maths behind the eight resize handles. */
import type { Annotation } from "../docStore";
import type { ResizeHandleType } from "./geometry";
import { isBoxAnnotation } from "./annotationOps";
import type { Rect } from "./types";

const MIN_SIZE = 12;

/** New bounds after dragging `handle` by (dx, dy). The opposite side stays where it is. */
export function resizeBounds(handle: ResizeHandleType, initial: Rect, dx: number, dy: number): Rect {
  const next = { ...initial };
  if (handle.includes("e")) {
    next.width = Math.max(MIN_SIZE, initial.width + dx);
  } else if (handle.includes("w")) {
    next.width = Math.max(MIN_SIZE, initial.width - dx);
    next.x = initial.x + (initial.width - next.width);
  }
  if (handle.includes("s")) {
    next.height = Math.max(MIN_SIZE, initial.height + dy);
  } else if (handle.includes("n")) {
    next.height = Math.max(MIN_SIZE, initial.height - dy);
    next.y = initial.y + (initial.height - next.height);
  }
  return next;
}

/**
 * Fits an annotation into `next`. Lines and drawings are scaled from `before`,
 * their state when the resize began, so rounding does not add up.
 */
export function applyResize(item: Annotation, before: Annotation | undefined, initial: Rect, next: Rect) {
  if (isBoxAnnotation(item)) {
    item.x = next.x;
    item.y = next.y;
    item.width = next.width;
    item.height = next.height;
    return;
  }
  if (!before || initial.width <= 0 || initial.height <= 0) return;

  const sx = next.width / initial.width;
  const sy = next.height / initial.height;
  const mapX = (x: number) => next.x + (x - initial.x) * sx;
  const mapY = (y: number) => next.y + (y - initial.y) * sy;

  if (item.type === "arrow" || item.type === "line") {
    item.startX = mapX(before.startX ?? 0);
    item.startY = mapY(before.startY ?? 0);
    item.endX = mapX(before.endX ?? 0);
    item.endY = mapY(before.endY ?? 0);
  } else if ((item.type === "stroke" || item.type === "highlighter") && before.points) {
    item.points = before.points.map((pt) => ({ x: mapX(pt.x), y: mapY(pt.y) }));
  }
}
