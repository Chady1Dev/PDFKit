<script lang="ts">
  import type { Writable } from "svelte/store";
  import type { OpenDocument } from "../../docStore";
  import type { OverlaySurface } from "../../editor/overlaySurface";
  import type { PointerController } from "../../editor/pointerController";
  import type { SearchHighlight, Size, ToolSettings } from "../../editor/types";

  export let doc: OpenDocument;
  /** Page size on screen and in PDF points. */
  export let width: number;
  export let height: number;
  export let pageSize: Size;
  export let tools: Writable<ToolSettings>;
  export let selectedIds: string[];
  export let searchMatch: SearchHighlight | null;
  export let surface: OverlaySurface;
  export let pointer: PointerController;
  export let cursor: string;
  /** When false, the mouse reaches the text layer and the links below the canvas. */
  export let interactive: boolean;

  const attachCanvas = surface.attach;
  const pointerState = pointer.state;
</script>

<!-- Annotations of this page, selection handles and mouse input -->
<canvas
  use:attachCanvas={{
    width,
    height,
    pdfWidth: pageSize.width,
    pdfHeight: pageSize.height,
    docId: doc.id,
    page: doc.currentPage,
    scale: doc.scale,
    annotations: doc.annotations[doc.currentPage] || [],
    selectedIds,
    searchMatch,
    tool: $tools.tool,
  }}
  style="cursor: {cursor}; pointer-events: {interactive ? 'auto' : 'none'};"
  class="absolute inset-0 w-full h-full touch-none z-10"
  on:mousedown={pointer.canvasMouseDown}
  on:mousemove={pointer.canvasMouseMove}
  on:mouseup={pointer.canvasMouseUp}
  on:mouseenter={pointer.canvasMouseEnter}
  on:mouseleave={pointer.canvasMouseLeave}
></canvas>

<!-- Brush preview of the precision and whiteout erasers -->
{#if $tools.tool === "eraser" && ($tools.eraserMode === "precision" || $tools.eraserMode === "whiteout") && $pointerState.overCanvas && $pointerState.eraserPos}
  <div
    class="pointer-events-none absolute -translate-x-1/2 -translate-y-1/2 rounded-full border-2 {$tools.eraserMode === 'whiteout' ? 'border-amber-500 bg-white/40' : 'border-indigo-600 bg-indigo-500/20'} shadow-xs flex items-center justify-center z-20"
    style="left: {$pointerState.eraserPos.x}px; top: {$pointerState.eraserPos.y}px; width: {$pointerState.eraserDiameter}px; height: {$pointerState.eraserDiameter}px;"
  >
    <div class="h-1 w-1 rounded-full {$tools.eraserMode === 'whiteout' ? 'bg-amber-500' : 'bg-indigo-600'}"></div>
  </div>
{/if}
