<script lang="ts">
  import { onDestroy } from "svelte";
  import { isRenderCancelled, type PdfDocHandle } from "../pdf";
  import type { Annotation } from "../docStore";
  import { drawSingleAnnotation } from "../editor/render";
  import { highlighterColors } from "../editor/types";
  import { t } from "../i18n";

  export let page: number;
  export let handle: PdfDocHandle;
  export let docVersion: number = 0;
  export let pageVersion: number = 0;
  export let annotations: Annotation[] = [];

  let canvas: HTMLCanvasElement;
  const THUMB_SCALE = 0.28;

  let loading = true;
  let error = false;
  /** What the picture shows: saving opens the document again, edits raise a version. */
  let renderedKey = "";
  let renderedHandle: PdfDocHandle | null = null;
  /** Only thumbnails on screen or close to it are drawn; a book has thousands. */
  let near = false;
  let activeRender: AbortController | null = null;

  function trackVisibility(node: HTMLElement) {
    const observer = new IntersectionObserver(
      (entries) => {
        near = entries[entries.length - 1].isIntersecting;
        if (!near) activeRender?.abort();
      },
      // The margin only counts for the scrolling list itself, not for the window around it.
      { root: node.closest(".overflow-y-auto"), rootMargin: "600px 0px" }
    );
    observer.observe(node);
    return { destroy: () => observer.disconnect() };
  }

  onDestroy(() => activeRender?.abort());

  async function loadThumb() {
    if (!handle || !page || !canvas) return;
    const currentKey = `${page}_${docVersion}_${pageVersion}`;
    if (renderedKey === currentKey && renderedHandle === handle) return;
    // The old picture stays until the new one is ready, so that edits do not make it blink.
    if (!renderedHandle) loading = true;
    renderedKey = currentKey;
    renderedHandle = handle;

    activeRender?.abort();
    const render = (activeRender = new AbortController());
    error = false;
    try {
      const rendered = await handle.renderPage(page, THUMB_SCALE, { signal: render.signal });
      if (render.signal.aborted) return;
      if (canvas) {
        canvas.width = rendered.width;
        canvas.height = rendered.height;
        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.drawImage(rendered, 0, 0);
          if (annotations && annotations.length > 0) {
            ctx.save();
            ctx.scale(THUMB_SCALE, THUMB_SCALE);
            for (const item of annotations) {
              drawSingleAnnotation(ctx, item, THUMB_SCALE, highlighterColors, () => {
                renderedKey = "";
                loadThumb();
              });
            }
            ctx.restore();
          }
        }
      }
    } catch (e) {
      if (render.signal.aborted || isRenderCancelled(e)) return;
      console.warn("Sidebar thumbnail error for page", page, e);
      error = true;
    } finally {
      if (activeRender === render) {
        activeRender = null;
        // Scrolled away before it was drawn: start over when it comes back.
        if (render.signal.aborted) renderedKey = "";
        else loading = false;
      }
    }
  }

  $: if (near && handle && page && canvas && docVersion !== undefined && pageVersion !== undefined) {
    loadThumb();
  }
</script>

<div use:trackVisibility class="relative flex w-full items-center justify-center overflow-hidden rounded bg-white shadow-xs dark:bg-zinc-800 min-h-[75px] border border-zinc-200/50 dark:border-zinc-700/50">
  {#if loading}
    <div class="flex h-20 w-full animate-pulse items-center justify-center bg-zinc-100 text-[11px] font-bold text-zinc-400 dark:bg-zinc-800">
      {page}
    </div>
  {:else if error}
    <div class="flex h-20 w-full items-center justify-center bg-zinc-100 text-[10px] text-zinc-400 dark:bg-zinc-800">
      {$t("Sayfa {page}", { page })}
    </div>
  {/if}
  <canvas
    bind:this={canvas}
    class="w-full h-auto object-contain block rounded transition-opacity {loading ? 'opacity-0 absolute' : 'opacity-100'}"
  ></canvas>
</div>
