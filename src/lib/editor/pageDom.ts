/**
 * Lookups that connect screen coordinates with PDF pages. ContinuousPage renders the
 * elements used here: `continuous-page-N` (frame) and `continuous-page-viewport-N` (paper).
 */
import type { Point, Size } from "./types";

/** A4 in PDF points, used while a page has not reported its size yet. */
const FALLBACK_PAGE_SIZE: Size = { width: 595, height: 842 };

export function getPageFrame(page: number): HTMLElement | null {
  return document.getElementById(`continuous-page-${page}`);
}

export function getPageViewport(page: number): HTMLElement | null {
  return document.getElementById(`continuous-page-viewport-${page}`);
}

export function getPagePdfDims(page: number): Size {
  const viewportEl = getPageViewport(page);
  if (viewportEl) {
    const w = Number(viewportEl.getAttribute("data-pdf-width"));
    const h = Number(viewportEl.getAttribute("data-pdf-height"));
    if (Number.isFinite(w) && w > 0 && Number.isFinite(h) && h > 0) {
      return { width: w, height: h };
    }
  }
  return { ...FALLBACK_PAGE_SIZE };
}

/** Converts a mouse position into PDF points of `page`, measured against `el`. */
export function toPdfPoint(e: MouseEvent, el: HTMLElement, page: number): Point {
  const rect = el.getBoundingClientRect();
  const dims = getPagePdfDims(page);
  return {
    x: ((e.clientX - rect.left) / Math.max(1, rect.width)) * dims.width,
    y: ((e.clientY - rect.top) / Math.max(1, rect.height)) * dims.height,
  };
}

/** Mouse position in PDF points of `page`, or null when that page is not in the DOM. */
export function getPagePos(e: MouseEvent, page: number): Point | null {
  const viewportEl = getPageViewport(page);
  return viewportEl ? toPdfPoint(e, viewportEl, page) : null;
}

/** Page at the given height of the window, or the nearest one when the point is in a gap. */
export function getPageAtClientY(clientY: number, pageCount: number): number | null {
  let closestPage: number | null = null;
  let minDistance = Infinity;

  for (let p = 1; p <= pageCount; p++) {
    const el = getPageViewport(p);
    if (!el) continue;
    const r = el.getBoundingClientRect();
    if (clientY >= r.top && clientY <= r.bottom) return p;
    const dist = Math.abs(clientY - (r.top + r.bottom) / 2);
    if (dist < minDistance) {
      minDistance = dist;
      closestPage = p;
    }
  }
  return closestPage;
}

/** Page whose middle is nearest to the middle of the scroll container. */
export function getCenteredPage(container: HTMLElement, pageCount: number, fallback: number): number {
  const centerY = container.scrollTop + container.clientHeight / 2;
  let closestPage = fallback;
  let minDistance = Infinity;

  for (let p = 1; p <= pageCount; p++) {
    const el = getPageFrame(p);
    if (!el) continue;
    const dist = Math.abs(el.offsetTop + el.offsetHeight / 2 - centerY);
    if (dist < minDistance) {
      minDistance = dist;
      closestPage = p;
    }
  }
  return closestPage;
}

/** Page number of the sidebar thumbnail under the cursor, used as a drop target. */
export function getSidebarPageAt(clientX: number, clientY: number, pageCount: number): number | null {
  const thumbEl = document.elementFromPoint(clientX, clientY)?.closest("[data-page-thumb]");
  const page = Number(thumbEl?.getAttribute("data-page-thumb"));
  return page && page >= 1 && page <= pageCount ? page : null;
}
