import type { Annotation } from "../docStore";
import { highlighterColors, opacityFactor, type Point, type ToolSettings } from "./types";

/** Below this distance in PDF points a press counts as a click and draws nothing. */
const MIN_DISTANCE = 5;

export interface DrawGesture {
  start: Point;
  end: Point;
  /** Path of the freehand tools. */
  points: Point[];
}

/** The annotation that a finished mouse gesture stands for, or null for a mere click. */
export function createDrawnAnnotation(
  s: ToolSettings,
  { start, end, points }: DrawGesture,
  scale: number
): Omit<Annotation, "id"> | null {
  const opacity = opacityFactor(s.opacity);

  switch (s.tool) {
    case "eraser": {
      if (s.eraserMode === "object" || points.length === 0) return null;
      // A single click leaves a dot, but a line needs two different points.
      const path =
        points.length === 1 ? [points[0], { x: points[0].x + 0.1, y: points[0].y + 0.1 }] : [...points];
      const strokeWidth = s.eraserSize / (scale || 1);
      return s.eraserMode === "precision"
        ? { type: "stroke", points: path, strokeWidth, blendMode: "destination-out" }
        : { type: "stroke", points: path, color: "#ffffff", strokeWidth, opacity: 1.0 };
    }
    case "pen":
      if (points.length < 2) return null;
      return { type: "stroke", points: [...points], color: s.color, strokeWidth: s.strokeWidth, opacity };
    case "highlighter":
      if (points.length < 2) return null;
      return { type: "highlighter", points: [...points], color: highlighterColors[0], strokeWidth: 18, opacity: 0.45 };
    case "arrow":
    case "line":
      if (Math.hypot(end.x - start.x, end.y - start.y) <= MIN_DISTANCE) return null;
      return {
        type: s.tool,
        startX: start.x,
        startY: start.y,
        endX: end.x,
        endY: end.y,
        color: s.color,
        strokeWidth: s.strokeWidth,
        opacity,
      };
    case "rect":
    case "circle":
    case "redact": {
      const width = Math.abs(end.x - start.x);
      const height = Math.abs(end.y - start.y);
      if (width <= MIN_DISTANCE && height <= MIN_DISTANCE) return null;
      const isRedact = s.tool === "redact";
      return {
        type: s.tool,
        x: Math.min(start.x, end.x),
        y: Math.min(start.y, end.y),
        width,
        height,
        color: isRedact ? "#000000" : s.color,
        fillColor: isRedact ? "#000000" : s.fillColor === "transparent" ? undefined : s.fillColor,
        strokeWidth: s.strokeWidth,
        opacity: isRedact ? 1.0 : opacity,
      };
    }
    default:
      return null;
  }
}
