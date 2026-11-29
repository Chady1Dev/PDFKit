<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import type { PdfDocHandle, PdfLink } from "../pdf";
  import type { Annotation } from "../docStore";
  import { drawSingleAnnotation, defaultHighlighterColors } from "../editor/render";
  import { FileText } from "@lucide/svelte";

  export let page: number;
  export let handle: PdfDocHandle;
  export let scale: number;
  export let isVisible: boolean = false;
  export let isCurrentPage: boolean = false;
  export let annotations: Annotation[] = [];
  export let onSelectPage: (p: number, e?: MouseEvent) => void;
  export let onLinkClick: (link: PdfLink) => void;
  export let onMouseDownPage: ((p: number, e: MouseEvent) => void) | undefined = undefined;
  export let onMouseMovePage: ((p: number, e: MouseEvent) => void) | undefined = undefined;

  let canvasEl: HTMLCanvasElement | null = null;
  let overlayEl: HTMLCanvasElement | null = null;
  let textLayerEl: HTMLDivElement | null = null;
  let pageDims = { width: 595, height: 842 }; // Immutable PDF point dimensions
  let hasLoadedDims = false;
  let dimsToken = 0;

  let renderedScale = 0;
  let renderedTextScale = 0;
  let isRendered = false;
  let lastHandle: PdfDocHandle | null = null;
  let lastCanvasEl: HTMLCanvasElement | null = null;
  let links: PdfLink[] = [];
  let linksLoadedForKey = "";

  // Serialized + debounced render control to prevent rapid-zoom race conditions
  let renderToken = 0;
  let isRenderingInFlight = false;
  let pendingRenderScale: number | null = null;
  let zoomDebounceTimer: ReturnType<typeof setTimeout> | null = null;

  async function updatePageDims() {
    if (!handle) return;
    const tok = ++dimsToken;
    const targetHandle = handle;
    try {
      const dims = await targetHandle.getPageDimensions(page);
      if (tok === dimsToken && handle === targetHandle && dims && dims.width > 0 && dims.height > 0) {
        pageDims = { width: dims.width, height: dims.height };
        hasLoadedDims = true;
      }
    } catch (e) {
      console.warn(`Dims error for page ${page}:`, e);
    }
  }

  onMount(() => {
    updatePageDims();
  });

  onDestroy(() => {
    if (zoomDebounceTimer) {
      clearTimeout(zoomDebounceTimer);
      zoomDebounceTimer = null;
    }
    renderToken++;
    dimsToken++;
  });

  $: pagePixelWidth = Math.round(pageDims.width * scale);
  $: pagePixelHeight = Math.round(pageDims.height * scale);

  $: if (handle !== lastHandle) {
    lastHandle = handle;
    hasLoadedDims = false;
    isRendered = false;
    renderedScale = 0;
    renderedTextScale = 0;
    pendingRenderScale = null;
    links = [];
    linksLoadedForKey = "";
    renderToken++;
    if (zoomDebounceTimer) {
      clearTimeout(zoomDebounceTimer);
      zoomDebounceTimer = null;
    }
    updatePageDims();
    if (isVisible) {
      tick().then(() => scheduleRender(true));
    }
  }

  $: if (!isVisible) {
    isRendered = false;
    renderedScale = 0;
    renderedTextScale = 0;
    pendingRenderScale = null;
    renderToken++;
    if (zoomDebounceTimer) {
      clearTimeout(zoomDebounceTimer);
      zoomDebounceTimer = null;
    }
  }

  $: if (isVisible && canvasEl && (!isRendered || Math.abs(renderedScale - scale) > 0.001 || canvasEl !== lastCanvasEl)) {
    lastCanvasEl = canvasEl;
    const targetScale = scale;
    const immediate = !isRendered;
    tick().then(() => scheduleRender(immediate, targetScale));
  }

  function scheduleRender(immediate: boolean, targetScale: number = scale) {
    if (zoomDebounceTimer) {
      clearTimeout(zoomDebounceTimer);
      zoomDebounceTimer = null;
    }
    if (!isVisible || !canvasEl || !handle) return;

    if (immediate) {
      runSerializedRender(targetScale);
    } else {
      zoomDebounceTimer = setTimeout(() => {
        zoomDebounceTimer = null;
        runSerializedRender(scale);
      }, 70);
    }
  }

  async function runSerializedRender(targetScale: number) {
    if (!isVisible || !canvasEl || !handle) return;

    if (isRenderingInFlight) {
      pendingRenderScale = targetScale;
      return;
    }

    isRenderingInFlight = true;
    pendingRenderScale = null;
    const token = ++renderToken;
    const targetHandle = handle;

    try {
      if (!hasLoadedDims) {
        await updatePageDims();
        if (token !== renderToken || !canvasEl || !isVisible || handle !== targetHandle) {
          return;
        }
      }

      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const renderScale = Math.min(targetScale * dpr, 4.5);
      const rendered = await targetHandle.renderPage(page, renderScale);

      if (token !== renderToken || !canvasEl || !isVisible || handle !== targetHandle) {
        return;
      }

      canvasEl.width = rendered.width;
      canvasEl.height = rendered.height;
      const ctx = canvasEl.getContext("2d");
      if (ctx) {
        ctx.drawImage(rendered, 0, 0);
      }

      isRendered = true;
      renderedScale = targetScale;

      if (textLayerEl) {
        textLayerEl.style.width = `${Math.round(pageDims.width * targetScale)}px`;
        textLayerEl.style.height = `${Math.round(pageDims.height * targetScale)}px`;
        textLayerEl.style.transform = "";
        try {
          await targetHandle.renderTextLayer(page, targetScale, textLayerEl);
          if (token === renderToken) {
            renderedTextScale = targetScale;
          }
        } catch {}
      }

      const linkKey = `${targetHandle.path}_${page}`;
      if (linksLoadedForKey !== linkKey) {
        try {
          const loadedLinks = await targetHandle.getPageLinks(page, 1.0);
          if (handle === targetHandle) {
            links = loadedLinks;
            linksLoadedForKey = linkKey;
          }
        } catch {
          if (handle === targetHandle) links = [];
        }
      }
    } catch (e) {
      console.error(`Error rendering continuous page ${page}:`, e);
    } finally {
      isRenderingInFlight = false;
      if (pendingRenderScale !== null && isVisible && canvasEl) {
        pendingRenderScale = null;
        if (Math.abs(renderedScale - scale) > 0.001) {
          runSerializedRender(scale);
        }
      }
    }
  }

  // Keep text layer visually aligned during the 70ms zoom debounce
  $: textLayerTransformStyle =
    renderedTextScale > 0 && Math.abs(scale - renderedTextScale) > 0.001
      ? `width: ${Math.round(pageDims.width * renderedTextScale)}px; height: ${Math.round(pageDims.height * renderedTextScale)}px; transform: scale(${scale / renderedTextScale}); transform-origin: 0 0;`
      : `width: ${pagePixelWidth}px; height: ${pagePixelHeight}px;`;

  function redrawPassiveOverlay(
    node: HTMLCanvasElement | null = overlayEl,
    w: number = pagePixelWidth,
    h: number = pagePixelHeight,
    dims: { width: number; height: number } = pageDims,
    list: Annotation[] = annotations,
    active: boolean = isCurrentPage,
    visible: boolean = isVisible,
    s: number = scale
  ) {
    if (!node || active || !visible || w <= 0 || h <= 0 || dims.width <= 0 || dims.height <= 0) return;

    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const targetW = Math.max(1, Math.round(w * dpr));
    const targetH = Math.max(1, Math.round(h * dpr));

    if (node.width !== targetW || node.height !== targetH) {
      node.width = targetW;
      node.height = targetH;
    }

    const ctx = node.getContext("2d");
    if (!ctx) return;

    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, targetW, targetH);

    if (!list || list.length === 0) return;

    const sx = targetW / dims.width;
    const sy = targetH / dims.height;
    ctx.setTransform(sx, 0, 0, sy, 0, 0);

    for (const ann of list) {
      drawSingleAnnotation(ctx, ann, s, defaultHighlighterColors, () => {
        redrawPassiveOverlay();
      });
    }

    ctx.setTransform(1, 0, 0, 1, 0, 0);
  }

  interface PassiveOverlayParams {
    width: number;
    height: number;
    pdfWidth: number;
    pdfHeight: number;
    isCurrentPage: boolean;
    isVisible: boolean;
    scale: number;
    annotations: Annotation[];
  }

  function syncPassiveOverlay(node: HTMLCanvasElement, params: PassiveOverlayParams) {
    const apply = (p: PassiveOverlayParams) => {
      redrawPassiveOverlay(
        node,
        p.width,
        p.height,
        { width: p.pdfWidth, height: p.pdfHeight },
        p.annotations,
        p.isCurrentPage,
        p.isVisible,
        p.scale
      );
    };
    apply(params);
    return {
      update(next: PassiveOverlayParams) {
        apply(next);
      },
    };
  }
</script>

<!-- svelte-ignore a11y-no-static-element-interactions -->
<div
  id="continuous-page-{page}"
  data-page={page}
  class="relative mb-3 flex flex-col items-center transition-colors w-fit rounded-xl p-2 {isCurrentPage ? 'ring-2 ring-indigo-500/80 bg-indigo-50/25 dark:bg-indigo-950/25 shadow-md' : 'hover:ring-1 hover:ring-indigo-400/40 cursor-pointer'}"
  style="width: {pagePixelWidth + 16}px; min-width: {pagePixelWidth + 16}px;"
  on:mousedown={(e) => {
    if (e.button === 1) return;
    if (onMouseDownPage) {
      onMouseDownPage(page, e);
    } else if (!isCurrentPage) {
      onSelectPage(page, e);
    }
  }}
  on:mousemove={(e) => {
    onMouseMovePage?.(page, e);
  }}
>
  <!-- Page Header Tag -->
  <div class="mb-1 flex items-center justify-between w-full px-1 text-[10px] text-zinc-400 dark:text-zinc-500 select-none">
    <span class="inline-flex items-center gap-1 font-semibold {isCurrentPage ? 'text-indigo-600 dark:text-indigo-400' : ''}">
      <FileText size={11} /> Sayfa {page}
    </span>
    {#if annotations.length > 0}
      <span class="text-[9px] bg-indigo-100 text-indigo-700 dark:bg-indigo-900/60 dark:text-indigo-300 px-1.5 py-0.2 rounded-full">
        {annotations.length} düzenleme
      </span>
    {/if}
  </div>

  <!-- Page Viewport Container -->
  <div
    id="continuous-page-viewport-{page}"
    data-pdf-width={pageDims.width}
    data-pdf-height={pageDims.height}
    class="relative rounded bg-white shadow-xl overflow-hidden"
    style="width: {pagePixelWidth}px; height: {pagePixelHeight}px; min-width: {pagePixelWidth}px; min-height: {pagePixelHeight}px;"
  >
    {#if isVisible}
      <canvas bind:this={canvasEl} class="block w-full h-full rounded bg-white"></canvas>

      <!-- Text Layer -->
      <div
        bind:this={textLayerEl}
        class="textLayer absolute left-0 top-0 select-text"
        style={textLayerTransformStyle}
      ></div>

      <!-- Clickable Links -->
      <div class="absolute inset-0 pointer-events-none">
        {#each links as link}
          <button
            type="button"
            class="absolute pointer-events-auto cursor-pointer rounded-xs bg-indigo-500/10 hover:bg-indigo-500/25 transition-colors border border-transparent hover:border-indigo-500/40"
            style="left: {link.rect[0] * scale}px; top: {link.rect[1] * scale}px; width: {(link.rect[2] - link.rect[0]) * scale}px; height: {(link.rect[3] - link.rect[1]) * scale}px;"
            title={link.url ? link.url : link.destPage ? `Sayfa ${link.destPage}'e git` : 'Bağlantı'}
            on:click|stopPropagation={() => onLinkClick(link)}
          ></button>
        {/each}
      </div>

      <!-- Overlay Canvas for passive annotations when not active -->
      <canvas
        bind:this={overlayEl}
        use:syncPassiveOverlay={{
          width: pagePixelWidth,
          height: pagePixelHeight,
          pdfWidth: pageDims.width,
          pdfHeight: pageDims.height,
          isCurrentPage,
          isVisible,
          scale,
          annotations,
        }}
        class="absolute inset-0 w-full h-full pointer-events-none {isCurrentPage ? 'hidden' : ''}"
      ></canvas>

      <!-- Interactive slot for active page -->
      {#if isCurrentPage}
        <slot {pagePixelWidth} {pagePixelHeight} {pageDims} />
      {/if}
    {:else}
      <!-- Virtual Windowing Skeleton Placeholder -->
      <div class="flex h-full w-full flex-col items-center justify-center bg-zinc-50 text-zinc-300 dark:bg-zinc-900 dark:text-zinc-700 select-none">
        <FileText size={32} class="animate-pulse" />
        <span class="mt-2 text-xs font-medium">Sayfa {page} yükleniyor...</span>
      </div>
    {/if}
  </div>
</div>
