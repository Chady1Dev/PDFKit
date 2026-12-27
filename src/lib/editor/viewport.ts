/** Scrolling between pages and zooming of the continuous page view. */
import { tick } from "svelte";
import { get, writable, type Readable } from "svelte/store";
import { openDocs, updateDocPage, updateDocScale, type OpenDocument } from "../docStore";
import { getCenteredPage, getPageAtClientY, getPageFrame, getPagePdfDims, getPageViewport } from "./pageDom";

const MIN_SCALE = 0.3;
const MAX_SCALE = 3.5;
export const DEFAULT_SCALE = 1.5;

/** Documents up to this length render all pages; longer ones only a window around the current page. */
const RENDER_ALL_LIMIT = 25;
const RENDER_BUFFER = 4;

export interface PageRange {
  start: number;
  end: number;
}

export interface ViewportHost {
  getDoc(): OpenDocument | null;
  getContainer(): HTMLElement | null;
  isReadingMode(): boolean;
}

/** The point that has to stay under the cursor while zooming, relative to a page. */
interface ZoomAnchor {
  docId: string;
  page: number;
  relX: number;
  relY: number;
  offsetX: number;
  offsetY: number;
  clientX: number;
  clientY: number;
  expiresAt: number;
}

export interface ViewportController {
  /** Pages that should be rendered; the rest show a placeholder. */
  visibleRange: Readable<PageRange>;
  scrollToPage(page: number, smooth?: boolean): void;
  /** Makes the page in the middle of the view the current one. */
  handleScroll(): void;
  zoomTo(scale: number, anchorClientX?: number, anchorClientY?: number): Promise<void>;
  zoomBy(delta: number, anchorClientX?: number, anchorClientY?: number): void;
  /** Resolve to false when there was nothing to fit. */
  fitToWidth(): Promise<boolean>;
  fitToPage(): Promise<boolean>;
  destroy(): void;
}

function rangeAround(page: number, pageCount: number): PageRange {
  const buf = pageCount <= RENDER_ALL_LIMIT ? pageCount : RENDER_BUFFER;
  return { start: Math.max(1, page - buf), end: Math.min(pageCount, page + buf) };
}

/** Reads the scale from the store: several wheel events can arrive before the view updates. */
function liveScale(doc: OpenDocument): number {
  return get(openDocs).find((d) => d.id === doc.id)?.scale ?? doc.scale;
}

export function createViewport(host: ViewportHost): ViewportController {
  const visibleRange = writable<PageRange>({ start: 1, end: 5 });

  /** While set, scroll events come from us and must not change the current page. */
  let programmaticScroll = false;
  let scrollTimer: ReturnType<typeof setTimeout> | null = null;
  let zoomLockTimer: ReturnType<typeof setTimeout> | null = null;
  let zoomToken = 0;
  let zoomAnchor: ZoomAnchor | null = null;

  function scrollToPage(page: number, smooth = true) {
    const doc = host.getDoc();
    if (!host.getContainer() || !doc) return;
    programmaticScroll = true;
    if (scrollTimer) clearTimeout(scrollTimer);

    visibleRange.set(rangeAround(page, doc.pageCount));
    setTimeout(() => {
      const el = getPageFrame(page);
      const container = host.getContainer();
      if (el && container) {
        const offset = host.isReadingMode() ? 65 : 20;
        const top = container.scrollTop + (el.getBoundingClientRect().top - container.getBoundingClientRect().top) - offset;
        container.scrollTo({ top: Math.max(0, top), behavior: smooth ? "smooth" : "auto" });
      }
      scrollTimer = setTimeout(() => {
        programmaticScroll = false;
      }, smooth ? 450 : 50);
    }, 25);
  }

  function handleScroll() {
    const doc = host.getDoc();
    const container = host.getContainer();
    if (!container || !doc || programmaticScroll) return;
    const page = getCenteredPage(container, doc.pageCount, doc.currentPage);
    if (page !== doc.currentPage) updateDocPage(doc.id, page);
    visibleRange.set(rangeAround(page, doc.pageCount));
  }

  /** Reuses the anchor of a zoom gesture in progress, otherwise takes a new one. Null when the page is missing. */
  function resolveAnchor(doc: OpenDocument, container: DOMRect, x: number, y: number): ZoomAnchor | null {
    const now = performance.now();
    if (
      zoomAnchor &&
      zoomAnchor.docId === doc.id &&
      now < zoomAnchor.expiresAt &&
      Math.hypot(x - zoomAnchor.clientX, y - zoomAnchor.clientY) <= 6
    ) {
      zoomAnchor.expiresAt = now + 180;
      return zoomAnchor;
    }
    const page = getPageAtClientY(y, doc.pageCount) ?? doc.currentPage;
    const pageRect = getPageViewport(page)?.getBoundingClientRect();
    if (!pageRect) return null;
    return {
      docId: doc.id,
      page,
      relX: (x - pageRect.left) / Math.max(1, pageRect.width),
      relY: (y - pageRect.top) / Math.max(1, pageRect.height),
      offsetX: x - container.left,
      offsetY: y - container.top,
      clientX: x,
      clientY: y,
      expiresAt: now + 180,
    };
  }

  async function zoomTo(scale: number, anchorClientX?: number, anchorClientY?: number) {
    const doc = host.getDoc();
    if (!doc) return;
    const clamped = Math.round(Math.max(MIN_SCALE, Math.min(MAX_SCALE, scale)) * 100) / 100;
    if (Math.abs(clamped - liveScale(doc)) < 0.001) return;

    const container = host.getContainer();
    if (!container) {
      updateDocScale(doc.id, clamped);
      return;
    }

    const rect = container.getBoundingClientRect();
    const anchor = resolveAnchor(
      doc,
      rect,
      anchorClientX ?? rect.left + rect.width / 2,
      anchorClientY ?? rect.top + rect.height / 2
    );
    zoomAnchor = anchor;
    if (!anchor) {
      updateDocScale(doc.id, clamped);
      return;
    }

    programmaticScroll = true;
    if (zoomLockTimer) clearTimeout(zoomLockTimer);
    zoomLockTimer = setTimeout(() => {
      programmaticScroll = false;
      zoomLockTimer = null;
    }, 150);

    const token = ++zoomToken;
    updateDocScale(doc.id, clamped);
    await tick();

    // Move the anchor point back to where it was on the screen.
    const current = host.getContainer();
    if (token !== zoomToken || !current) return;
    const pageRect = getPageViewport(anchor.page)?.getBoundingClientRect();
    if (!pageRect) return;
    const currentRect = current.getBoundingClientRect();
    const targetX = pageRect.left + anchor.relX * pageRect.width;
    const targetY = pageRect.top + anchor.relY * pageRect.height;
    current.scrollLeft += targetX - (currentRect.left + anchor.offsetX);
    current.scrollTop += targetY - (currentRect.top + anchor.offsetY);
  }

  function zoomBy(delta: number, anchorClientX?: number, anchorClientY?: number) {
    const doc = host.getDoc();
    if (doc) zoomTo(liveScale(doc) + delta, anchorClientX, anchorClientY);
  }

  async function currentPageSize(doc: OpenDocument) {
    const page = doc.currentPage || 1;
    const fallback = getPagePdfDims(page);
    try {
      const dims = await doc.handle.getPageDimensions(page);
      if (dims && dims.width > 0 && dims.height > 0) return dims;
    } catch {}
    return fallback;
  }

  async function fitToWidth() {
    const doc = host.getDoc();
    const container = host.getContainer();
    if (!doc || !container) return false;
    const availableW = container.clientWidth - 48;
    const page = await currentPageSize(doc);
    await zoomTo(availableW / page.width);
    return true;
  }

  async function fitToPage() {
    const doc = host.getDoc();
    const container = host.getContainer();
    if (!doc || !container) return false;
    const availableW = container.clientWidth - 48;
    const availableH = container.clientHeight - 80;
    const page = await currentPageSize(doc);
    await zoomTo(Math.min(availableW / page.width, availableH / page.height));
    return true;
  }

  function destroy() {
    if (zoomLockTimer) clearTimeout(zoomLockTimer);
    if (scrollTimer) clearTimeout(scrollTimer);
  }

  return { visibleRange, scrollToPage, handleScroll, zoomTo, zoomBy, fitToWidth, fitToPage, destroy };
}
