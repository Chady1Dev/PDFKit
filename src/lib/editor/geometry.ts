import type { Annotation } from "../docStore";

export interface BoundingBox {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
  width: number;
  height: number;
}

/**
 * Calculates the bounding box for an array of annotations in unscaled page coordinates.
 */
export function calculateAnnotationsBoundingBox(
  items: Annotation[],
  unscaledWidth: number,
  unscaledHeight: number,
  padding: number = 8
): BoundingBox | null {
  if (!items || items.length === 0) return null;

  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;

  for (const item of items) {
    if (item.type === "pen" || item.type === "stroke" || item.type === "highlighter") {
      const pts = item.points || [];
      for (const pt of pts) {
        if (pt.x < minX) minX = pt.x;
        if (pt.y < minY) minY = pt.y;
        if (pt.x > maxX) maxX = pt.x;
        if (pt.y > maxY) maxY = pt.y;
      }
      const pad = (item.strokeWidth || 10) * 1.5;
      minX -= pad; minY -= pad; maxX += pad; maxY += pad;
    } else if (item.type === "arrow" || item.type === "line") {
      const sx = item.startX ?? item.x ?? 0;
      const sy = item.startY ?? item.y ?? 0;
      const ex = item.endX ?? sx;
      const ey = item.endY ?? sy;
      minX = Math.min(minX, sx - 15, ex - 15);
      minY = Math.min(minY, sy - 15, ey - 15);
      maxX = Math.max(maxX, sx + 15, ex + 15);
      maxY = Math.max(maxY, sy + 15, ey + 15);
    } else if (item.rects && item.rects.length > 0) {
      for (const r of item.rects) {
        minX = Math.min(minX, r.x - padding);
        minY = Math.min(minY, r.y - padding);
        maxX = Math.max(maxX, r.x + r.width + padding);
        maxY = Math.max(maxY, r.y + r.height + padding);
      }
    } else {
      const x = item.x ?? 0;
      const y = item.y ?? 0;
      const w = item.width || (item.type === "text" ? 250 : 50);
      const h = item.height || (item.type === "text" ? 50 : 50);
      minX = Math.min(minX, x - padding);
      minY = Math.min(minY, y - padding);
      maxX = Math.max(maxX, x + w + padding);
      maxY = Math.max(maxY, y + h + padding);
    }
  }

  if (!isFinite(minX) || !isFinite(minY) || !isFinite(maxX) || !isFinite(maxY)) {
    return null;
  }

  minX = Math.max(0, Math.floor(minX));
  minY = Math.max(0, Math.floor(minY));
  maxX = Math.min(unscaledWidth, Math.ceil(maxX));
  maxY = Math.min(unscaledHeight, Math.ceil(maxY));

  if (maxX <= minX || maxY <= minY) return null;

  return {
    minX,
    minY,
    maxX,
    maxY,
    width: maxX - minX,
    height: maxY - minY,
  };
}

/**
 * Checks whether point (px, py) is inside rectangle [rx, ry, rw, rh]
 */
export function isPointInRect(
  px: number,
  py: number,
  rx: number,
  ry: number,
  rw: number,
  rh: number
): boolean {
  return px >= rx && px <= rx + rw && py >= ry && py <= ry + rh;
}

export type ResizeHandleType = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

export interface ResizeHandle {
  type: ResizeHandleType;
  x: number;
  y: number;
  cursor: string;
}

export function isDarkColor(hex: string): boolean {
  if (!hex || hex === "transparent") return false;
  const c = hex.replace("#", "");
  if (c.length !== 6) return false;
  const r = parseInt(c.substring(0, 2), 16);
  const g = parseInt(c.substring(2, 4), 16);
  const b = parseInt(c.substring(4, 6), 16);
  const yiq = (r * 299 + g * 587 + b * 114) / 1000;
  return yiq < 140;
}

export function distanceToSegment(
  px: number,
  py: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number
): number {
  const l2 = (x2 - x1) ** 2 + (y2 - y1) ** 2;
  if (l2 === 0) return Math.hypot(px - x1, py - y1);
  let t = ((px - x1) * (x2 - x1) + (py - y1) * (y2 - y1)) / l2;
  t = Math.max(0, Math.min(1, t));
  return Math.hypot(px - (x1 + t * (x2 - x1)), py - (y1 + t * (y2 - y1)));
}

export function getAnnotationBounds(
  item: Annotation
): { x: number; y: number; width: number; height: number } | null {
  if (item.rects && item.rects.length > 0) {
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const r of item.rects) {
      if (r.x < minX) minX = r.x;
      if (r.y < minY) minY = r.y;
      if (r.x + r.width > maxX) maxX = r.x + r.width;
      if (r.y + r.height > maxY) maxY = r.y + r.height;
    }
    return {
      x: minX,
      y: minY,
      width: Math.max(12, maxX - minX),
      height: Math.max(12, maxY - minY),
    };
  }
  if (item.type === "rect" || item.type === "redact" || item.type === "image" || item.type === "text" || item.type === "circle") {
    return {
      x: item.x ?? 0,
      y: item.y ?? 0,
      width: item.width ?? 40,
      height: item.height ?? 30,
    };
  }
  if (item.type === "arrow" || item.type === "line") {
    const minX = Math.min(item.startX ?? 0, item.endX ?? 0);
    const minY = Math.min(item.startY ?? 0, item.endY ?? 0);
    const maxX = Math.max(item.startX ?? 0, item.endX ?? 0);
    const maxY = Math.max(item.startY ?? 0, item.endY ?? 0);
    return {
      x: minX,
      y: minY,
      width: Math.max(12, maxX - minX),
      height: Math.max(12, maxY - minY),
    };
  }
  if (item.type === "stroke" || item.type === "highlighter") {
    if (!item.points || item.points.length === 0) return null;
    let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
    for (const p of item.points) {
      if (p.x < minX) minX = p.x;
      if (p.x > maxX) maxX = p.x;
      if (p.y < minY) minY = p.y;
      if (p.y > maxY) maxY = p.y;
    }
    return {
      x: minX,
      y: minY,
      width: Math.max(12, maxX - minX),
      height: Math.max(12, maxY - minY),
    };
  }
  return null;
}

export function getDistanceToAnnotationEdge(item: Annotation, px: number, py: number): number {
  if (item.rects && item.rects.length > 0) {
    for (const r of item.rects) {
      if (px >= r.x && px <= r.x + r.width && py >= r.y && py <= r.y + r.height) {
        return 0;
      }
    }
    let minDist = Infinity;
    for (const r of item.rects) {
      const dTop = distanceToSegment(px, py, r.x, r.y, r.x + r.width, r.y);
      const dBottom = distanceToSegment(px, py, r.x, r.y + r.height, r.x + r.width, r.y + r.height);
      const dLeft = distanceToSegment(px, py, r.x, r.y, r.x, r.y + r.height);
      const dRight = distanceToSegment(px, py, r.x + r.width, r.y, r.x + r.width, r.y + r.height);
      minDist = Math.min(minDist, dTop, dBottom, dLeft, dRight);
    }
    return minDist;
  }
  if (item.type === "line" || item.type === "arrow") {
    return distanceToSegment(px, py, item.startX ?? 0, item.startY ?? 0, item.endX ?? 0, item.endY ?? 0);
  }
  if (item.type === "rect") {
    const x = item.x ?? 0;
    const y = item.y ?? 0;
    const w = item.width ?? 40;
    const h = item.height ?? 30;
    const minX = Math.min(x, x + w);
    const maxX = Math.max(x, x + w);
    const minY = Math.min(y, y + h);
    const maxY = Math.max(y, y + h);
    const dTop = distanceToSegment(px, py, minX, minY, maxX, minY);
    const dBottom = distanceToSegment(px, py, minX, maxY, maxX, maxY);
    const dLeft = distanceToSegment(px, py, minX, minY, minX, maxY);
    const dRight = distanceToSegment(px, py, maxX, minY, maxX, maxY);
    return Math.min(dTop, dBottom, dLeft, dRight);
  }
  if (item.type === "redact" || item.type === "image" || item.type === "text") {
    const x = item.x ?? 0;
    const y = item.y ?? 0;
    const w = item.width ?? 40;
    const h = item.height ?? 30;
    const minX = Math.min(x, x + w);
    const maxX = Math.max(x, x + w);
    const minY = Math.min(y, y + h);
    const maxY = Math.max(y, y + h);
    if (px >= minX && px <= maxX && py >= minY && py <= maxY) return 0;
    const dTop = distanceToSegment(px, py, minX, minY, maxX, minY);
    const dBottom = distanceToSegment(px, py, minX, maxY, maxX, maxY);
    const dLeft = distanceToSegment(px, py, minX, minY, minX, maxY);
    const dRight = distanceToSegment(px, py, maxX, minY, maxX, maxY);
    return Math.min(dTop, dBottom, dLeft, dRight);
  }
  if (item.type === "circle") {
    const x = item.x ?? 0;
    const y = item.y ?? 0;
    const w = item.width ?? 40;
    const h = item.height ?? 30;
    const minX = Math.min(x, x + w);
    const minY = Math.min(y, y + h);
    const cx = minX + Math.abs(w) / 2;
    const cy = minY + Math.abs(h) / 2;
    const rx = Math.max(1, Math.abs(w) / 2);
    const ry = Math.max(1, Math.abs(h) / 2);
    const avgR = (rx + ry) / 2;
    const distFromCenter = Math.hypot(px - cx, py - cy);
    return Math.abs(distFromCenter - avgR);
  }
  if (item.type === "stroke" || item.type === "highlighter") {
    if (!item.points || item.points.length === 0) return Infinity;
    let minDist = Infinity;
    for (let i = 0; i < item.points.length; i++) {
      const p = item.points[i];
      const d = Math.hypot(p.x - px, p.y - py);
      if (d < minDist) minDist = d;
      if (i > 0) {
        const segD = distanceToSegment(px, py, item.points[i - 1].x, item.points[i - 1].y, p.x, p.y);
        if (segD < minDist) minDist = segD;
      }
    }
    return minDist;
  }
  return Infinity;
}

export function findHitAnnotation(pos: { x: number; y: number }, list: Annotation[]): Annotation | null {
  let bestItem: Annotation | null = null;
  let minDistance = 18;

  for (let i = list.length - 1; i >= 0; i--) {
    const a = list[i];
    const dist = getDistanceToAnnotationEdge(a, pos.x, pos.y);
    if (dist < minDistance) {
      minDistance = dist;
      bestItem = a;
    }
  }
  return bestItem;
}

export function getResizeHandles(bounds: { x: number; y: number; width: number; height: number }): ResizeHandle[] {
  const { x, y, width, height } = bounds;
  const midX = x + width / 2;
  const midY = y + height / 2;
  const right = x + width;
  const bottom = y + height;

  return [
    { type: "nw", x, y, cursor: "nwse-resize" },
    { type: "n", x: midX, y, cursor: "ns-resize" },
    { type: "ne", x: right, y, cursor: "nesw-resize" },
    { type: "e", x: right, y: midY, cursor: "ew-resize" },
    { type: "se", x: right, y: bottom, cursor: "nwse-resize" },
    { type: "s", x: midX, y: bottom, cursor: "ns-resize" },
    { type: "sw", x, y: bottom, cursor: "nesw-resize" },
    { type: "w", x, y: midY, cursor: "ew-resize" },
  ];
}

export function findHitResizeHandle(
  pos: { x: number; y: number },
  bounds: { x: number; y: number; width: number; height: number },
  scale: number
): ResizeHandle | null {
  const handles = getResizeHandles(bounds);
  const tolerance = 9 / scale;
  for (const h of handles) {
    if (Math.hypot(pos.x - h.x, pos.y - h.y) <= tolerance) {
      return h;
    }
  }
  return null;
}
