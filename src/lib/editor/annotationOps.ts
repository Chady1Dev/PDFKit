/** Pure operations on annotation objects. Nothing here touches stores or the DOM. */
import type { Annotation } from "../docStore";
import type { Point, Size } from "./types";

export interface StyleUpdates {
  color?: string;
  fillColor?: string | null;
  strokeWidth?: number;
  opacity?: number;
  fontSize?: number;
}

export function newAnnotationId(): string {
  return Math.random().toString(36).slice(2);
}

/** Types positioned by x/y/width/height, as opposed to end points or point lists. */
export function isBoxAnnotation(item: Annotation): boolean {
  return (
    item.type === "rect" ||
    item.type === "redact" ||
    item.type === "image" ||
    item.type === "text" ||
    item.type === "circle"
  );
}

/** Applies style changes in place. Returns false when none of the ids is in the list. */
export function applyStyleUpdates(list: Annotation[], ids: string[], updates: StyleUpdates): boolean {
  const selected = new Set(ids);
  let changed = false;
  for (const item of list) {
    if (!selected.has(item.id)) continue;
    if (updates.color !== undefined) item.color = updates.color;
    if (updates.fillColor !== undefined) {
      item.fillColor = updates.fillColor === "transparent" || !updates.fillColor ? undefined : updates.fillColor;
    }
    if (updates.strokeWidth !== undefined) item.strokeWidth = updates.strokeWidth;
    if (updates.opacity !== undefined) item.opacity = updates.opacity;
    if (updates.fontSize !== undefined && item.type === "text") item.fontSize = updates.fontSize;
    changed = true;
  }
  return changed;
}

/** Deep copy that keeps the decoded image element, which JSON cannot carry. */
export function copyAnnotation(item: Annotation): Annotation {
  return { ...JSON.parse(JSON.stringify(item)), imageEl: item.imageEl };
}

/** Copy with a new id, shifted by `offset` but kept inside the page. */
export function pasteCopy(orig: Annotation, offset: number, page: Size): Annotation {
  const copy: Annotation = JSON.parse(JSON.stringify(orig));
  copy.id = newAnnotationId();
  if (orig.imageEl) copy.imageEl = orig.imageEl;

  if (copy.x !== undefined && copy.y !== undefined) {
    copy.x = Math.min(Math.max(10, copy.x + offset), page.width - (copy.width || 40));
    copy.y = Math.min(Math.max(10, copy.y + offset), page.height - (copy.height || 40));
  } else if (
    copy.startX !== undefined && copy.startY !== undefined &&
    copy.endX !== undefined && copy.endY !== undefined
  ) {
    copy.startX += offset;
    copy.startY += offset;
    copy.endX += offset;
    copy.endY += offset;
  } else if (copy.points && copy.points.length > 0) {
    copy.points = copy.points.map((p) => ({
      x: Math.min(Math.max(10, p.x + offset), page.width - 10),
      y: Math.min(Math.max(10, p.y + offset), page.height - 10),
    }));
  }
  return copy;
}

/** Moves the items, as one group, to the middle of a page of the given size. */
export function centerOnPage(items: Annotation[], page: Size) {
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  for (const it of items) {
    if (it.x !== undefined) {
      minX = Math.min(minX, it.x);
      maxX = Math.max(maxX, it.x + (it.width || 60));
    }
    if (it.y !== undefined) {
      minY = Math.min(minY, it.y);
      maxY = Math.max(maxY, it.y + (it.height || 25));
    }
    if (it.startX !== undefined && it.endX !== undefined) {
      minX = Math.min(minX, it.startX, it.endX);
      maxX = Math.max(maxX, it.startX, it.endX);
    }
    if (it.startY !== undefined && it.endY !== undefined) {
      minY = Math.min(minY, it.startY, it.endY);
      maxY = Math.max(maxY, it.startY, it.endY);
    }
    for (const pt of it.points ?? []) {
      minX = Math.min(minX, pt.x);
      maxX = Math.max(maxX, pt.x);
      minY = Math.min(minY, pt.y);
      maxY = Math.max(maxY, pt.y);
    }
  }
  if (minX === Infinity || minY === Infinity) return;

  const shiftX = page.width / 2 - (minX + Math.max(10, maxX - minX) / 2);
  const shiftY = page.height / 2 - (minY + Math.max(10, maxY - minY) / 2);
  for (const it of items) {
    if (it.x !== undefined) it.x += shiftX;
    if (it.y !== undefined) it.y += shiftY;
    if (it.startX !== undefined) it.startX += shiftX;
    if (it.endX !== undefined) it.endX += shiftX;
    if (it.startY !== undefined) it.startY += shiftY;
    if (it.endY !== undefined) it.endY += shiftY;
    it.points?.forEach((p) => { p.x += shiftX; p.y += shiftY; });
  }
}

/** Position of an annotation when a drag started. */
export interface PositionSnapshot {
  id: string;
  x?: number;
  y?: number;
  startX?: number;
  startY?: number;
  endX?: number;
  endY?: number;
  points?: Point[];
}

export function snapshotPosition(a: Annotation): PositionSnapshot {
  return {
    id: a.id,
    x: a.x,
    y: a.y,
    startX: a.startX,
    startY: a.startY,
    endX: a.endX,
    endY: a.endY,
    points: a.points ? a.points.map((p) => ({ ...p })) : undefined,
  };
}

/** Places one annotation at its drag start position plus the given distance. */
export function translateFrom(item: Annotation, snap: PositionSnapshot, dx: number, dy: number) {
  if (isBoxAnnotation(item)) {
    item.x = (snap.x ?? 0) + dx;
    item.y = (snap.y ?? 0) + dy;
  } else if (item.type === "arrow" || item.type === "line") {
    item.startX = (snap.startX ?? 0) + dx;
    item.startY = (snap.startY ?? 0) + dy;
    item.endX = (snap.endX ?? 0) + dx;
    item.endY = (snap.endY ?? 0) + dy;
  } else if (item.type === "stroke" || item.type === "highlighter") {
    if (!snap.points || !item.points) return;
    for (let i = 0; i < snap.points.length; i++) {
      if (!item.points[i]) continue;
      item.points[i].x = snap.points[i].x + dx;
      item.points[i].y = snap.points[i].y + dy;
    }
  }
}
