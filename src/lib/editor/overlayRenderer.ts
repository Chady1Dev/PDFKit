/** Draws the interactive overlay of the current page: annotations, selection and unfinished strokes. */
import type { Annotation } from "../docStore";
import { drawSingleAnnotation, renderArrow } from "./render";
import { getAnnotationBounds, getResizeHandles } from "./geometry";
import { highlighterColors, opacityFactor, type Point, type SearchHighlight, type Size, type ToolSettings } from "./types";

const SELECTION_COLOR = "#2563eb";

export interface OverlayScene {
  annotations: Annotation[];
  /** Page size in PDF points; everything is drawn in this unit. */
  pageSize: Size;
  scale: number;
  selectedIds: string[];
  searchMatch: SearchHighlight | null;
}

/** Everything needed to draw a shape or stroke while the mouse button is still down. */
export interface DraftStroke {
  settings: ToolSettings;
  start: Point;
  current: Point;
  points: Point[];
}

/** Runs `draw` with the context scaled so that one unit is one PDF point. */
function inPageUnits(ctx: CanvasRenderingContext2D, pageSize: Size, draw: () => void) {
  const sx = ctx.canvas.width / Math.max(1, pageSize.width);
  const sy = ctx.canvas.height / Math.max(1, pageSize.height);
  ctx.save();
  ctx.setTransform(sx, 0, 0, sy, 0, 0);
  draw();
  ctx.restore();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
}

export function drawOverlay(ctx: CanvasRenderingContext2D, scene: OverlayScene, onImageLoad: () => void) {
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, ctx.canvas.width, ctx.canvas.height);

  inPageUnits(ctx, scene.pageSize, () => {
    for (const item of scene.annotations) {
      drawSingleAnnotation(ctx, item, scene.scale, highlighterColors, onImageLoad);
    }
    if (scene.searchMatch) drawSearchMatch(ctx, scene.searchMatch, scene.scale);
    if (scene.selectedIds.length === 1) drawSingleSelection(ctx, scene);
    else if (scene.selectedIds.length > 1) drawMultiSelection(ctx, scene);
  });
}

function drawSearchMatch(ctx: CanvasRenderingContext2D, match: SearchHighlight, scale: number) {
  ctx.save();
  ctx.fillStyle = "rgba(250, 204, 21, 0.4)";
  ctx.strokeStyle = "#eab308";
  ctx.lineWidth = 2 / scale;
  ctx.fillRect(match.x - 2, match.y - 1, match.width + 4, match.height + 2);
  ctx.strokeRect(match.x - 2, match.y - 1, match.width + 4, match.height + 2);
  ctx.restore();
}

/** Outline with eight round resize handles. Locked items get the outline only. */
function drawSingleSelection(ctx: CanvasRenderingContext2D, scene: OverlayScene) {
  const selectedItem = scene.annotations.find((a) => a.id === scene.selectedIds[0]);
  const bounds = selectedItem && getAnnotationBounds(selectedItem);
  if (!selectedItem || !bounds) return;

  ctx.save();
  ctx.strokeStyle = SELECTION_COLOR;
  ctx.lineWidth = 1.5 / scene.scale;
  ctx.strokeRect(bounds.x, bounds.y, bounds.width, bounds.height);

  if (!selectedItem.locked) {
    for (const h of getResizeHandles(bounds)) {
      ctx.beginPath();
      ctx.arc(h.x, h.y, 4.5 / scene.scale, 0, Math.PI * 2);
      ctx.fillStyle = "#ffffff";
      ctx.fill();
      ctx.strokeStyle = SELECTION_COLOR;
      ctx.lineWidth = 1.5 / scene.scale;
      ctx.stroke();
    }
  }
  ctx.restore();
}

/** Dashed outline with corner dots around every selected item. */
function drawMultiSelection(ctx: CanvasRenderingContext2D, scene: OverlayScene) {
  const { scale } = scene;
  const selected = new Set(scene.selectedIds);
  ctx.save();
  ctx.strokeStyle = SELECTION_COLOR;
  ctx.lineWidth = 1.5 / scale;
  ctx.setLineDash([4 / scale, 3 / scale]);
  for (const item of scene.annotations) {
    if (!selected.has(item.id)) continue;
    const bounds = getAnnotationBounds(item);
    if (!bounds) continue;
    ctx.strokeRect(bounds.x - 2, bounds.y - 2, bounds.width + 4, bounds.height + 4);
    const dotSize = 4 / scale;
    ctx.fillStyle = SELECTION_COLOR;
    ctx.fillRect(bounds.x - 3, bounds.y - 3, dotSize, dotSize);
    ctx.fillRect(bounds.x + bounds.width - 1, bounds.y - 3, dotSize, dotSize);
    ctx.fillRect(bounds.x - 3, bounds.y + bounds.height - 1, dotSize, dotSize);
    ctx.fillRect(bounds.x + bounds.width - 1, bounds.y + bounds.height - 1, dotSize, dotSize);
  }
  ctx.restore();
}

/** Draws the unfinished shape on top of an already drawn overlay. */
export function drawDraft(ctx: CanvasRenderingContext2D, pageSize: Size, scale: number, draft: DraftStroke) {
  const { settings: s, start, current, points } = draft;
  const box = {
    x: Math.min(start.x, current.x),
    y: Math.min(start.y, current.y),
    width: Math.abs(current.x - start.x),
    height: Math.abs(current.y - start.y),
  };
  const hasFill = s.fillColor && s.fillColor !== "transparent";
  const hasStroke = s.color && s.color !== "transparent";

  inPageUnits(ctx, pageSize, () => {
    switch (s.tool) {
      case "eraser":
        if (s.eraserMode === "precision") {
          ctx.globalCompositeOperation = "destination-out";
          strokePolyline(ctx, points, "rgba(0,0,0,1)", s.eraserSize / (scale || 1));
        } else if (s.eraserMode === "whiteout") {
          strokePolyline(ctx, points, "#ffffff", s.eraserSize / (scale || 1));
        }
        break;
      case "pen":
        strokePolyline(ctx, points, s.color, s.strokeWidth);
        break;
      case "highlighter":
        strokePolyline(ctx, points, highlighterColors[0], 18);
        break;
      case "rect":
        ctx.globalAlpha = opacityFactor(s.opacity);
        if (hasFill) {
          ctx.fillStyle = s.fillColor;
          ctx.fillRect(box.x, box.y, box.width, box.height);
        }
        if (hasStroke) {
          ctx.strokeStyle = s.color;
          ctx.lineWidth = s.strokeWidth;
          ctx.strokeRect(box.x, box.y, box.width, box.height);
        }
        break;
      case "redact":
        ctx.fillStyle = "#000000";
        ctx.fillRect(box.x, box.y, box.width, box.height);
        break;
      case "circle":
        ctx.globalAlpha = opacityFactor(s.opacity);
        ctx.beginPath();
        ctx.ellipse(box.x + box.width / 2, box.y + box.height / 2, box.width / 2, box.height / 2, 0, 0, Math.PI * 2);
        if (hasFill) {
          ctx.fillStyle = s.fillColor;
          ctx.fill();
        }
        if (hasStroke) {
          ctx.strokeStyle = s.color;
          ctx.lineWidth = s.strokeWidth;
          ctx.stroke();
        }
        break;
      case "line":
        ctx.strokeStyle = s.color;
        ctx.lineWidth = s.strokeWidth;
        ctx.beginPath();
        ctx.moveTo(start.x, start.y);
        ctx.lineTo(current.x, current.y);
        ctx.stroke();
        break;
      case "arrow":
        renderArrow(ctx, start.x, start.y, current.x, current.y, s.color, s.strokeWidth, opacityFactor(s.opacity));
        break;
    }
  });
}

function strokePolyline(ctx: CanvasRenderingContext2D, points: Point[], color: string, width: number) {
  if (points.length < 2) return;
  ctx.strokeStyle = color;
  ctx.lineWidth = width;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.beginPath();
  ctx.moveTo(points[0].x, points[0].y);
  for (let i = 1; i < points.length; i++) ctx.lineTo(points[i].x, points[i].y);
  ctx.stroke();
}
