/** Size and line breaks of added texts, and keeping annotations on their page. */
import type { Annotation } from "../docStore";
import { snapshotPosition, translateFrom } from "./annotationOps";
import { getAnnotationBounds } from "./geometry";
import type { Point, Size } from "./types";

/** Distance between two lines, as a share of the font size. Same as DEFAULT_LINE_HEIGHT in annotate.rs. */
export const LINE_HEIGHT = 1.2;
/** Height of the selection frame around the last line. */
const LAST_LINE_HEIGHT = 1.35;
/** Free space between a text and the edge of the page, in PDF points. */
const PAGE_MARGIN = 4;

const measuring = document.createElement("canvas").getContext("2d")!;

function lineWidth(line: string, fontSize: number): number {
  measuring.font = `${fontSize}px sans-serif`;
  return measuring.measureText(line).width;
}

export function textSize(text: string, fontSize: number): Size {
  const lines = text.split("\n");
  return {
    width: Math.ceil(Math.max(...lines.map((line) => lineWidth(line, fontSize)))),
    height: fontSize * (LINE_HEIGHT * (lines.length - 1) + LAST_LINE_HEIGHT),
  };
}

/** Breaks lines that are wider than `maxWidth`, inside a word only if it does not fit on its own. */
export function wrapText(text: string, fontSize: number, maxWidth: number): string {
  const fits = (line: string) => lineWidth(line, fontSize) <= maxWidth;
  const wrapLine = (line: string): string[] => {
    if (fits(line)) return [line];
    const lines: string[] = [];
    let current = "";
    for (const word of line.split(" ")) {
      const longer = current ? `${current} ${word}` : word;
      if (fits(longer)) {
        current = longer;
        continue;
      }
      if (current) lines.push(current);
      current = "";
      for (const char of word) {
        if (current && !fits(current + char)) {
          lines.push(current);
          current = "";
        }
        current += char;
      }
    }
    if (current) lines.push(current);
    return lines;
  };
  return text.split("\n").flatMap(wrapLine).join("\n");
}

/** How far a frame has to move to lie inside the page. One that is too large keeps its top left corner visible. */
export function shiftIntoPage(frame: Point & Size, page: Size, margin = 0): Point {
  const shift = (start: number, length: number, limit: number) => {
    const last = limit - margin - length;
    return Math.max(margin, Math.min(start, last)) - start;
  };
  return { x: shift(frame.x, frame.width, page.width), y: shift(frame.y, frame.height, page.height) };
}

/** Breaks and places a text so that all of it is on the page. */
export function layoutText(text: string, fontSize: number, pos: Point, page: Size) {
  const wrapped = wrapText(text, fontSize, page.width - 2 * PAGE_MARGIN);
  const size = textSize(wrapped, fontSize);
  const shift = shiftIntoPage({ ...pos, ...size }, page, PAGE_MARGIN);
  return { text: wrapped, ...size, x: pos.x + shift.x, y: pos.y + shift.y };
}

/** Moves the items back onto the page as one group. */
export function keepOnPage(items: Annotation[], page: Size) {
  const frames = items.map(getAnnotationBounds).filter((b) => b !== null);
  if (frames.length === 0) return;
  const x = Math.min(...frames.map((b) => b.x));
  const y = Math.min(...frames.map((b) => b.y));
  const width = Math.max(...frames.map((b) => b.x + b.width)) - x;
  const height = Math.max(...frames.map((b) => b.y + b.height)) - y;
  const shift = shiftIntoPage({ x, y, width, height }, page);
  if (shift.x === 0 && shift.y === 0) return;
  for (const item of items) translateFrom(item, snapshotPosition(item), shift.x, shift.y);
}
