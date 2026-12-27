/** Turns the annotations of a page into the images and texts that Rust stamps onto the PDF. */
import type { OverlayTextPayload, PageOverlayPayload } from "../api";
import { loadAnnotationImage, type Annotation } from "../docStore";
import { tr } from "../i18n";
import type { PdfDocHandle } from "../pdf";
import type { BoundingBox } from "./geometry";
import { drawSingleAnnotation } from "./render";
import { LINE_HEIGHT } from "./textLayout";
import type { Point, Size } from "./types";

/** About 180 DPI, enough for crisp lines in print. */
const SAVE_SCALE = 2.5;

/** The browser cannot create larger pictures reliably; posters are drawn at a lower resolution. */
const MAX_SIDE = 16_000;
const MAX_PIXELS = 80_000_000;

/** Above this share of the page a cropped image saves nothing over a full one. */
const MAX_CROP_SHARE = 0.85;

/** Same defaults as in `drawSingleAnnotation`. */
const DEFAULT_TEXT_COLOR = "#9333ea";
const DEFAULT_FONT_SIZE = 18;

/**
 * Letters that the embedded font has and that need no shaping: Latin, Greek, Cyrillic and
 * common symbols. Emoji, Arabic or Chinese would come out wrong and stay part of the picture.
 */
const PLAIN_TEXT = /^[\n\u0020-\u007E\u00A0-\u024F\u0370-\u03FF\u0400-\u052F\u1E00-\u1EFF\u2010-\u2026\u2030-\u203A\u20AC\u20BA\u2122]+$/;

/** How the annotations of one page are written to the file. Order is kept within each list. */
export interface PagePlan {
  redactions: Annotation[];
  /** Lies under a redaction, at least partly: becomes part of the page image and is gone. */
  burnt: Annotation[];
  /** Drawn into a transparent picture. */
  raster: Annotation[];
  /** Written as real, searchable text above that picture. */
  texts: Annotation[];
}

const isEraser = (item: Annotation) => item.blendMode === "destination-out";
const isPlainText = (item: Annotation) =>
  item.type === "text" && item.x !== undefined && item.y !== undefined && PLAIN_TEXT.test(item.text ?? "");

function touches(a: BoundingBox | null, b: BoundingBox | null): boolean {
  return !!a && !!b && a.minX < b.maxX && b.minX < a.maxX && a.minY < b.maxY && b.minY < a.maxY;
}

const measuring = document.createElement("canvas").getContext("2d")!;

function boxAround(points: Point[], reach = 0): BoundingBox | null {
  if (points.length === 0) return null;
  // One point more, because edges are smoothed.
  const pad = reach + 1;
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => p.y);
  const minX = xs.reduce((a, b) => Math.min(a, b)) - pad;
  const maxX = xs.reduce((a, b) => Math.max(a, b)) + pad;
  const minY = ys.reduce((a, b) => Math.min(a, b)) - pad;
  const maxY = ys.reduce((a, b) => Math.max(a, b)) + pad;
  return { minX, minY, maxX, maxY, width: maxX - minX, height: maxY - minY };
}

/**
 * Where `drawSingleAnnotation` leaves ink, in page points. The stored width and height cannot be
 * used for that: they describe the selection frame, which a text with a new font size outgrows.
 * An area that is too small would leave covered content in the file.
 */
export function inkArea(item: Annotation): BoundingBox | null {
  const { x = 0, y = 0 } = item;
  const line = (width: number) => (item.strokeWidth || width) / 2;

  if (item.rects?.length) {
    const corners = item.rects.flatMap((r) => [
      { x: r.x, y: r.y },
      { x: r.x + r.width, y: r.y + r.height },
    ]);
    return boxAround(corners, line(2));
  }
  switch (item.type) {
    case "stroke":
    case "highlighter":
      return boxAround(item.points ?? [], line(18));
    case "line":
    case "arrow": {
      if (item.startX === undefined || item.startY === undefined || item.endX === undefined || item.endY === undefined) return null;
      const width = item.strokeWidth || 3;
      const ends = [{ x: item.startX, y: item.startY }, { x: item.endX, y: item.endY }];
      return boxAround(ends, item.type === "line" ? width : Math.max(15, width * 3.8));
    }
    case "text": {
      measuring.font = `${item.fontSize || DEFAULT_FONT_SIZE}px sans-serif`;
      measuring.textBaseline = "top";
      const lineHeight = (item.fontSize || DEFAULT_FONT_SIZE) * LINE_HEIGHT;
      return boxAround(
        (item.text ?? "").split("\n").flatMap((line, i) => {
          const m = measuring.measureText(line);
          const top = y + i * lineHeight;
          return [
            { x: x - Math.max(0, m.actualBoundingBoxLeft), y: top - Math.max(0, m.actualBoundingBoxAscent) },
            { x: x + Math.max(m.width, m.actualBoundingBoxRight), y: top + m.actualBoundingBoxDescent },
          ];
        })
      );
    }
    case "image":
      return boxAround([{ x, y }, { x: x + (item.width || 120), y: y + (item.height || 60) }]);
    case "redact":
      return boxAround([{ x, y }, { x: x + (item.width || 0), y: y + (item.height || 0) }]);
    default:
      return boxAround([{ x, y }, { x: x + (item.width || 0), y: y + (item.height || 0) }], line(3));
  }
}

export function planPage(list: Annotation[]): PagePlan {
  const plan: PagePlan = { redactions: [], burnt: [], raster: [], texts: [] };
  /** Areas that everything below them has to be merged into. */
  const burntAreas: BoundingBox[] = [];
  const rasterAreas: BoundingBox[] = [];

  // From top to bottom, because only what lies above an item decides about it.
  for (const item of [...list].reverse()) {
    const area = inkArea(item);
    if (item.type === "redact") {
      plan.redactions.push(item);
      if (area) burntAreas.push(area);
    } else if (isEraser(item)) {
      // Rubs out what is below it, wherever that ends up.
      plan.burnt.push(item);
      plan.raster.push(item);
      if (area) rasterAreas.push(area);
    } else if (area && burntAreas.some((a) => touches(a, area))) {
      plan.burnt.push(item);
      burntAreas.push(area);
    } else if (isPlainText(item) && !rasterAreas.some((a) => touches(a, area))) {
      plan.texts.push(item);
    } else {
      plan.raster.push(item);
      if (area) rasterAreas.push(area);
    }
  }

  for (const key of ["burnt", "raster"] as const) {
    if (plan[key].every(isEraser)) plan[key] = [];
  }
  for (const items of Object.values(plan)) items.reverse();
  return plan;
}

/** The part of the page that the items cover, or null if they all lie outside. */
function coveredArea(items: Annotation[], page: Size): BoundingBox | null {
  const areas = items.filter((item) => !isEraser(item)).map(inkArea).filter((a) => a !== null);
  if (areas.length === 0) return null;
  const minX = Math.max(0, Math.floor(Math.min(...areas.map((a) => a.minX))));
  const minY = Math.max(0, Math.floor(Math.min(...areas.map((a) => a.minY))));
  const maxX = Math.min(page.width, Math.ceil(Math.max(...areas.map((a) => a.maxX))));
  const maxY = Math.min(page.height, Math.ceil(Math.max(...areas.map((a) => a.maxY))));
  if (maxX <= minX || maxY <= minY) return null;
  return { minX, minY, maxX, maxY, width: maxX - minX, height: maxY - minY };
}

function scaleFor({ width, height }: Size): number {
  return Math.min(SAVE_SCALE, MAX_SIDE / Math.max(width, height), Math.sqrt(MAX_PIXELS / (width * height)));
}

function createCanvas(size: Size): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const canvas = document.createElement("canvas");
  canvas.width = size.width;
  canvas.height = size.height;
  return [canvas, canvas.getContext("2d")!];
}

async function toPng(canvas: HTMLCanvasElement, errorMessage: string): Promise<Uint8Array> {
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!blob) throw new Error(errorMessage);
  return new Uint8Array(await blob.arrayBuffer());
}

/** Draws annotations, given in PDF points, into a transparent picture of `size` pixels. */
function drawLayer(items: Annotation[], size: Size, scaleX: number, scaleY: number, originX = 0, originY = 0) {
  const [canvas, ctx] = createCanvas(size);
  ctx.scale(scaleX, scaleY);
  ctx.translate(-originX, -originY);
  for (const item of items) drawSingleAnnotation(ctx, item, SAVE_SCALE);
  return canvas;
}

function toOverlayText(item: Annotation): OverlayTextPayload {
  return {
    text: item.text!,
    x: item.x!,
    y: item.y!,
    font_size: item.fontSize || DEFAULT_FONT_SIZE,
    color: item.color || DEFAULT_TEXT_COLOR,
    opacity: item.opacity ?? 1,
  };
}

export interface PageOverlays {
  overlays: PageOverlayPayload[];
  /** Annotations that can still be edited after saving. */
  editable: Annotation[];
}

/**
 * Overlays for one page: at most one that replaces the page (redactions) and one on top of it.
 * `handle` is the document as it will be below the annotations.
 */
export async function buildPageOverlays(handle: PdfDocHandle, page: number, list: Annotation[]): Promise<PageOverlays> {
  await Promise.all(list.map(loadAnnotationImage));
  const dims = await handle.getPageDimensions(page);
  const plan = planPage(list);
  const overlays: PageOverlayPayload[] = [];

  // Redactions are burnt into an image of the page, which then replaces the page content.
  // The text underneath is physically gone afterwards.
  if (plan.redactions.length > 0) {
    const rendered = await handle.renderPage(page, scaleFor(dims));
    const [canvas, ctx] = createCanvas(rendered);
    const sx = rendered.width / Math.max(1, dims.width);
    const sy = rendered.height / Math.max(1, dims.height);
    ctx.drawImage(rendered, 0, 0);
    ctx.drawImage(drawLayer(plan.burnt, rendered, sx, sy), 0, 0);
    // Always last, so that nothing can show through.
    ctx.drawImage(drawLayer(plan.redactions, rendered, sx, sy), 0, 0);
    overlays.push({
      page,
      png_data: await toPng(canvas, tr("Sayfa {page} sansür katmanı işlenemedi", { page })),
      replace_page_content: true,
    });
  }

  const covered = coveredArea(plan.raster, dims);
  if (covered || plan.texts.length > 0) {
    const overlay: PageOverlayPayload = { page, png_data: [], texts: plan.texts.map(toOverlayText) };
    if (covered) {
      const crop = covered.width * covered.height < dims.width * dims.height * MAX_CROP_SHARE ? covered : null;
      const area = crop ?? { minX: 0, minY: 0, maxY: dims.height, ...dims };
      const scale = scaleFor(area);
      const size = { width: Math.ceil(area.width * scale), height: Math.ceil(area.height * scale) };
      const layer = drawLayer(
        plan.raster, size, size.width / area.width, size.height / area.height, area.minX, area.minY
      );
      overlay.png_data = await toPng(layer, tr("Sayfa {page} çizim katmanı işlenemedi", { page }));
      // PDF coordinates start at the bottom left.
      overlay.bbox = crop ? [crop.minX, dims.height - crop.maxY, crop.width, crop.height] : null;
    }
    overlays.push(overlay);
  }

  const gone = new Set([...plan.redactions, ...plan.burnt.filter((item) => !isEraser(item))]);
  return { overlays, editable: list.filter((item) => !gone.has(item)) };
}
