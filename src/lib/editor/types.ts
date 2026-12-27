/** Shared types and defaults of the PDF editor. */

export type ShapeToolType = "rect" | "circle" | "arrow" | "line";

export type ToolMode =
  | "select"
  | "text"
  | "pen"
  | "highlighter"
  | "eraser"
  | ShapeToolType
  | "redact"
  | "signature";

/**
 * "object" removes a whole annotation, "precision" rubs out drawings only,
 * "whiteout" paints white over the page background as well.
 */
export type EraserMode = "object" | "precision" | "whiteout";

export type StyleTab = "stroke" | "fill";

export type TextMarkupAction = "highlight" | "underline" | "strikethrough";

export interface Point {
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface Rect extends Point, Size {}

/** The search hit to outline on the page. Structurally equal to PdfSearchBar's match type. */
export interface SearchHighlight extends Rect {
  page: number;
}

/** Current tool and drawing style, shared by the toolbar, the pointer controller and the renderer. */
export interface ToolSettings {
  tool: ToolMode;
  /** Shape shown on the split button, i.e. what a click on it selects. */
  shapeTool: ShapeToolType;
  styleTab: StyleTab;
  color: string;
  fillColor: string;
  strokeWidth: number;
  fontSize: number;
  /** Percent, 10 to 100. */
  opacity: number;
  eraserMode: EraserMode;
  eraserSize: number;
}

export const defaultToolSettings: ToolSettings = {
  tool: "select",
  shapeTool: "rect",
  styleTab: "stroke",
  color: "#9333ea",
  fillColor: "transparent",
  strokeWidth: 3,
  fontSize: 18,
  opacity: 100,
  eraserMode: "object",
  eraserSize: 24,
};

export const highlighterColors = [
  "rgba(250, 204, 21, 0.45)",
  "rgba(74, 222, 128, 0.45)",
  "rgba(56, 189, 248, 0.45)",
  "rgba(244, 114, 182, 0.45)",
];

/** Annotations store opacity as a 0..1 factor, the UI as a percentage. */
export function opacityFactor(percent: number): number {
  return percent < 100 ? percent / 100 : 1.0;
}
