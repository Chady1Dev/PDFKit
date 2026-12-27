<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import {
    X, ChevronLeft, ChevronRight, HelpCircle, Info, Printer,
    Layers, Check, LayoutGrid, FileText, Settings
  } from "@lucide/svelte";
  import type { OpenDocument } from "../docStore";
  import {
    baseName,
    getSystemPrinters,
    openPrinterProperties,
    directPrintPages,
    type PrinterInfo,
    type PrintOptions,
    type PrintOverlay,
    type PrintProgress,
    type PrintRasterPage,
  } from "../api";
  import { drawSingleAnnotation } from "../editor/render";
  import { pushToast } from "../stores";
  import { errorText, msg, t, tr } from "../i18n";

  export let doc: OpenDocument;
  export let onClose: () => void;

  // Printer selection
  /** Also what the core reports if it finds no printer; every other name comes from Windows. */
  const DEFAULT_PRINTER: string = msg("Varsayılan Sistem Yazıcısı");
  let printerList: PrinterInfo[] = [];
  let printerName = DEFAULT_PRINTER;
  let copies = 1;
  let collate = true; // Harmanla
  let isGrayscale = false;

  // Pages to print
  let pageSelection: "all" | "current" | "range" = "all";
  let pageRange = `1-${doc.pageCount}`;
  let previewTargetIndex = 0;

  // Sizing & tabs
  type LayoutTab = "size" | "multiple";
  const LAYOUT_TABS: [LayoutTab, string][] = [["size", msg("Boyut")], ["multiple", msg("Çoklu (N-Up)")]];
  let activeTab: LayoutTab = "size";
  let sizingMode: "fit" | "actual" | "shrink" | "custom" = "fit";
  let customScale = 100;

  // Multiple pages per sheet (N-Up)
  let pagesPerSheet: 2 | 4 | 6 = 2;
  let pageOrder: "horizontal" | "vertical" = "horizontal";
  let printPageBorders = true;

  // Orientation
  let orientation: "auto" | "portrait" | "landscape" = "auto";
  let currentDetectedLandscape = false;
  let commentsMode: "doc_and_marks" | "doc_only" | "marks_only" = "doc_and_marks";

  // Paper & Margins (Standard A4 Defaults)
  let paperSize: "A4" | "A3" | "Letter" | "Legal" = "A4";
  let marginLeftMm = 15;
  let marginRightMm = 15;
  let marginTopMm = 15;
  let marginBottomMm = 15;

  const paperDimensions: Record<string, { label: string; widthMm: number; heightMm: number; css: string }> = {
    A4: { label: "A4 (210 x 297 mm)", widthMm: 210, heightMm: 297, css: "A4" },
    A3: { label: "A3 (297 x 420 mm)", widthMm: 297, heightMm: 420, css: "A3" },
    Letter: { label: msg("Letter (215,9 x 279,4 mm)"), widthMm: 215.9, heightMm: 279.4, css: "letter" },
    Legal: { label: msg("Legal (215,9 x 355,6 mm)"), widthMm: 215.9, heightMm: 355.6, css: "legal" },
  };

  // Preview state
  let previewCanvas: HTMLCanvasElement;
  let isRenderingPreview = false;
  let isPrinting = false;
  let printProgress: PrintProgress | null = null;
  // Set after the Windows renderer failed mid-job, so a retry goes through pdf.js.
  let preferPdfJs = false;

  $: printerLabel = (name: string) => (name === DEFAULT_PRINTER ? $t(name) : name);

  // Calculated info
  $: targetPages = parsePageRange(pageSelection, pageRange, doc);
  $: if (previewTargetIndex >= targetPages.length) {
    previewTargetIndex = Math.max(0, targetPages.length - 1);
  }
  $: pagesOnSheet = activeTab === "multiple" ? pagesPerSheet : 1;
  $: totalSheets = Math.ceil(targetPages.length / pagesOnSheet);
  $: previewSheet = Math.floor(previewTargetIndex / pagesOnSheet);
  $: currentPreviewPageNum = targetPages[previewSheet * pagesOnSheet] || 1;

  function parsePageRange(sel: string, rng: string, currentDoc: OpenDocument): number[] {
    if (sel === "current") return [currentDoc.currentPage];
    if (sel === "all") {
      return Array.from({ length: currentDoc.pageCount }, (_, i) => i + 1);
    }
    const pages: Set<number> = new Set();
    const parts = rng.split(",");
    for (const part of parts) {
      const trimmed = part.trim();
      if (trimmed.includes("-")) {
        const [start, end] = trimmed.split("-").map(Number);
        if (Number.isInteger(start) && Number.isInteger(end)) {
          for (let i = Math.max(1, start); i <= Math.min(currentDoc.pageCount, end); i++) {
            pages.add(i);
          }
        }
      } else {
        const p = Number(trimmed);
        if (Number.isInteger(p) && p >= 1 && p <= currentDoc.pageCount) {
          pages.add(p);
        }
      }
    }
    return Array.from(pages).sort((a, b) => a - b);
  }

  onMount(async () => {
    try {
      const res = await getSystemPrinters();
      if (res && res.printers.length > 0) {
        printerList = res.printers;
        printerName = res.default_printer || res.printers[0].name;
      }
    } catch (e) {
      console.warn("getSystemPrinters error:", e);
    }
    renderPreview();
  });

  let isOpeningProperties = false;

  async function openPropertiesDialog() {
    if (isOpeningProperties) return;
    isOpeningProperties = true;
    try {
      pushToast(tr("'{printer}' yazıcı tercihleri penceresi açılıyor...", { printer: printerLabel(printerName) }), "info");
      await openPrinterProperties(printerName);
    } catch (e) {
      pushToast(tr("Yazıcı özellikleri açılamadı: {error}", { error: tr(String(e)) }), "error");
    } finally {
      isOpeningProperties = false;
    }
  }


  // Same values as the print layout in printer.rs, so preview and paper agree.
  const NUP_MARGIN_MM = 9.5;
  const NUP_GUTTER_MM = 3;
  const PT_TO_MM = 25.4 / 72;

  /**
   * Scale for everything the webview rasterises for print: 300 DPI, less for
   * poster-sized pages whose canvas would get too large. The page itself is
   * normally rendered natively at the printer's own resolution.
   */
  const rasterScale = (width: number, height: number) =>
    Math.min(300 / 72, Math.sqrt(40_000_000 / (width * height)), 16_000 / Math.max(width, height));

  /** Draws the page's annotations on a transparent canvas, or returns null if there are none. */
  async function renderMarks(pageNum: number, width: number, height: number, scale: number): Promise<HTMLCanvasElement | null> {
    const list = doc.annotations?.[pageNum] ?? [];
    if (list.length === 0) return null;
    for (const item of list) {
      if (item.type === "image" && item.imageData && !item.imageEl?.naturalWidth) {
        const img = new Image();
        img.src = item.imageData;
        await img.decode();
        item.imageEl = img;
      }
    }
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext("2d")!;
    ctx.scale(scale, scale);
    for (const item of list) drawSingleAnnotation(ctx, item, scale);
    return canvas;
  }

  async function renderSinglePageToCanvas(pageNum: number, scale = 0.8): Promise<HTMLCanvasElement> {
    const rendered = await doc.handle.renderPage(pageNum, scale);
    const canvas = document.createElement("canvas");
    canvas.width = rendered.width;
    canvas.height = rendered.height;
    const ctx = canvas.getContext("2d")!;

    if (commentsMode !== "marks_only") {
      ctx.drawImage(rendered, 0, 0);
    }
    if (commentsMode !== "doc_only") {
      const marks = await renderMarks(pageNum, canvas.width, canvas.height, scale);
      if (marks) ctx.drawImage(marks, 0, 0);
    }
    return canvas;
  }

  async function canvasToPng(canvas: HTMLCanvasElement): Promise<Uint8Array> {
    const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
    // Free the pixels now instead of waiting for garbage collection.
    canvas.width = canvas.height = 0;
    if (!blob) throw new Error(msg("Baskı sayfası oluşturulamadı."));
    return new Uint8Array(await blob.arrayBuffer());
  }

  const PREVIEW_SCALE = 0.7;

  /** Keeps an emptied or out-of-range number field from breaking the layout. */
  const clampPercent = (value: number) => Math.min(400, Math.max(25, value || 100));

  /** Lets a preview that is still being drawn notice that a newer one has started. */
  let previewRun = 0;

  async function renderPreview() {
    if (!doc || !previewCanvas) return;
    const run = ++previewRun;
    isRenderingPreview = true;
    try {
      const rendered = await renderSinglePageToCanvas(currentPreviewPageNum, PREVIEW_SCALE);
      if (run !== previewRun) return;
      const isLandscape = orientation === "landscape" || (orientation === "auto" && rendered.width > rendered.height);
      currentDetectedLandscape = isLandscape;

      const paperInfo = paperDimensions[paperSize] || paperDimensions.A4;

      // Real sheet dimensions for preview container
      const sheetW = isLandscape ? 380 : Math.round(380 * (paperInfo.widthMm / paperInfo.heightMm));
      const sheetH = isLandscape ? Math.round(380 * (paperInfo.widthMm / paperInfo.heightMm)) : 380;

      previewCanvas.width = sheetW;
      previewCanvas.height = sheetH;
      const ctx = previewCanvas.getContext("2d");
      if (!ctx) return;

      // Clean sheet background with crisp white paper
      ctx.fillStyle = "#ffffff";
      ctx.fillRect(0, 0, sheetW, sheetH);

      if (activeTab === "multiple") {
        // N-up preview
        const count = pagesPerSheet;
        const sheetPages = targetPages.slice(previewSheet * count, (previewSheet + 1) * count);
        const cols = count === 2 ? (isLandscape ? 2 : 1) : 2;
        const rows = count === 2 ? (isLandscape ? 1 : 2) : (count === 4 ? 2 : 3);
        const pxPerMm = sheetW / (isLandscape ? paperInfo.heightMm : paperInfo.widthMm);
        const margin = NUP_MARGIN_MM * pxPerMm;
        const gutter = NUP_GUTTER_MM * pxPerMm;
        const cellW = (sheetW - 2 * margin) / cols;
        const cellH = (sheetH - 2 * margin) / rows;
        const boxW = cellW - 2 * gutter;
        const boxH = cellH - 2 * gutter;

        for (let i = 0; i < sheetPages.length; i++) {
          const col = pageOrder === "horizontal" ? (i % cols) : Math.floor(i / rows);
          const row = pageOrder === "horizontal" ? Math.floor(i / cols) : (i % rows);
          const x = margin + col * cellW + gutter;
          const y = margin + row * cellH + gutter;
          const pCanvas = await renderSinglePageToCanvas(sheetPages[i], 0.35);
          if (run !== previewRun) return;

          const fitScale = Math.min(boxW / pCanvas.width, boxH / pCanvas.height);
          const drawW = pCanvas.width * fitScale;
          const drawH = pCanvas.height * fitScale;
          const drawX = x + (boxW - drawW) / 2;
          const drawY = y + (boxH - drawH) / 2;

          ctx.drawImage(pCanvas, drawX, drawY, drawW, drawH);
          if (printPageBorders) {
            ctx.strokeStyle = "#cbd5e1";
            ctx.lineWidth = 1;
            ctx.strokeRect(drawX, drawY, drawW, drawH);
          }
        }
      } else {
        // Standard single page preview
        // Calculate margin boxes on preview sheet
        const scaleFactor = sheetW / (isLandscape ? paperInfo.heightMm : paperInfo.widthMm);
        const ml = marginLeftMm * scaleFactor;
        const mr = marginRightMm * scaleFactor;
        const mt = marginTopMm * scaleFactor;
        const mb = marginBottomMm * scaleFactor;

        const availW = Math.max(20, sheetW - ml - mr);
        const availH = Math.max(20, sheetH - mt - mb);

        // Canvas pixels to sheet pixels at 100 %, and the factor that fills the margins.
        const realScale = (PT_TO_MM * scaleFactor) / PREVIEW_SCALE;
        const fitScale = Math.min(availW / rendered.width, availH / rendered.height);
        const drawScale = {
          fit: fitScale,
          actual: realScale,
          shrink: Math.min(fitScale, realScale),
          custom: realScale * (clampPercent(customScale) / 100),
        }[sizingMode];
        const drawW = rendered.width * drawScale;
        const drawH = rendered.height * drawScale;

        const drawX = ml + (availW - drawW) / 2;
        const drawY = mt + (availH - drawH) / 2;

        ctx.drawImage(rendered, drawX, drawY, drawW, drawH);

        // Subtle dashed indicator for printable margin boundary
        ctx.strokeStyle = "rgba(99, 102, 241, 0.3)";
        ctx.lineWidth = 1;
        ctx.setLineDash([4, 4]);
        ctx.strokeRect(ml, mt, availW, availH);
        ctx.setLineDash([]);
      }
    } catch (e) {
      console.warn("Preview render error:", e);
    } finally {
      if (run === previewRun) isRenderingPreview = false;
    }
  }

  $: if (
    currentPreviewPageNum ||
    commentsMode ||
    activeTab ||
    pagesPerSheet ||
    pageOrder ||
    printPageBorders ||
    orientation ||
    isGrayscale ||
    paperSize ||
    sizingMode ||
    customScale ||
    targetPages
  ) {
    renderPreview();
  }

  function printOptions(): PrintOptions {
    const nup = activeTab === "multiple";
    return {
      printer_name: printerName,
      doc_title: doc.name,
      copies: Math.min(99, Math.max(1, Math.floor(copies || 1))),
      collate,
      orientation,
      margins: nup
        ? { left: NUP_MARGIN_MM, right: NUP_MARGIN_MM, top: NUP_MARGIN_MM, bottom: NUP_MARGIN_MM }
        : { left: marginLeftMm, right: marginRightMm, top: marginTopMm, bottom: marginBottomMm },
      grayscale: isGrayscale,
      sizing: sizingMode,
      custom_scale: clampPercent(customScale),
      pages_per_sheet: nup ? pagesPerSheet : 1,
      page_order: pageOrder,
      page_borders: printPageBorders,
    };
  }

  /**
   * Lets Windows render the PDF at the printer's resolution. Only annotations
   * are rasterised here. Returns false if Windows cannot open the file, in
   * which case nothing has been printed.
   */
  async function printNatively(options: PrintOptions, pages: number[]): Promise<boolean> {
    const overlays: PrintOverlay[] = [];
    if (commentsMode !== "doc_only") {
      for (const page of pages) {
        if (!doc.annotations?.[page]?.length) continue;
        const { width, height } = await doc.handle.getPageDimensions(page);
        const scale = rasterScale(width, height);
        const marks = await renderMarks(page, Math.ceil(width * scale), Math.ceil(height * scale), scale);
        if (marks) overlays.push({ page, png: await canvasToPng(marks) });
      }
    }
    const response = await directPrintPages({
      document: {
        options,
        source_path: doc.path,
        source_bytes: doc.cleanPdfBytes ?? doc.decryptedBytes ?? null,
        pages,
        overlays,
        marks_only: commentsMode === "marks_only",
      },
    });
    if (!response.fallback_reason) return true;
    if (response.job_cancelled) {
      preferPdfJs = true;
      throw new Error(
        tr('{reason}. İş iptal edildi; yeniden "Yazdır" derseniz yedek yöntem kullanılacak.', {
          reason: tr(response.fallback_reason),
        })
      );
    }
    console.warn("Windows PDF renderer unavailable, using pdf.js:", response.fallback_reason);
    return false;
  }

  /** Fallback: rasterises with pdf.js and hands over one sheet at a time. */
  async function printWithPdfJs(options: PrintOptions, pages: number[]) {
    const { session, sheets } = await directPrintPages({ begin: { options, pages } });
    if (session === null) throw new Error(msg("Yazdırma oturumu açılamadı."));
    try {
      for (const [index, sheet] of sheets.entries()) {
        const rasters: PrintRasterPage[] = [];
        for (const page of sheet) {
          const { width, height } = await doc.handle.getPageDimensions(page);
          const png = await canvasToPng(await renderSinglePageToCanvas(page, rasterScale(width, height)));
          rasters.push({ png, width_pt: width, height_pt: height });
        }
        await directPrintPages({ sheet: { session, pages: rasters } });
        printProgress = { done: index + 1, total: sheets.length };
      }
      await directPrintPages({ end: { session } });
    } catch (e) {
      await directPrintPages({ abort: { session } }).catch(() => {});
      throw e;
    }
  }

  async function handlePrint() {
    isPrinting = true;
    printProgress = null;
    let stopListening: (() => void) | undefined;
    try {
      const pages = targetPages;
      if (pages.length === 0) {
        pushToast(tr("Yazdırılacak sayfa seçilmedi."), "warning");
        return;
      }
      const options = printOptions();
      const printer = printerLabel(printerName);
      pushToast(
        tr("{n} sayfa ({copies} kopya) '{printer}' yazıcısına doğrudan iletiliyor...", {
          n: pages.length,
          copies: options.copies,
          printer,
        }),
        "info"
      );

      stopListening = await listen<PrintProgress>("print-progress", (event) => (printProgress = event.payload));
      const printed = !preferPdfJs && (await printNatively(options, pages));
      if (!printed) await printWithPdfJs(options, pages);

      pushToast(tr("Yazdırma komutu '{printer}' yazıcısına başarıyla gönderildi.", { printer }), "success");
      onClose();
    } catch (e: any) {
      pushToast(tr("Doğrudan yazdırma hatası: {error}", { error: errorText(e) }), "error");
    } finally {
      stopListening?.();
      isPrinting = false;
    }
  }
</script>

<!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
<div
  class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-xs p-4"
  on:click|self={onClose}
>
  <div class="relative flex w-full max-w-4xl flex-col rounded-xl border border-zinc-300 bg-[#f4f4f4] text-zinc-900 shadow-2xl dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100 font-sans text-xs">
    <!-- Title Bar -->
    <div class="flex items-center justify-between border-b border-zinc-200 bg-white/80 px-4 py-2.5 dark:border-zinc-800 dark:bg-zinc-800/80 rounded-t-xl">
      <div class="flex items-center gap-2">
        <Printer size={16} class="text-indigo-600 dark:text-indigo-400" />
        <h3 class="text-sm font-semibold">{$t("Yazdır")} - {baseName(doc.name)}</h3>
      </div>
      <button
        class="rounded p-1 text-zinc-400 hover:bg-zinc-200 hover:text-zinc-800 dark:hover:bg-zinc-700 dark:hover:text-zinc-100"
        on:click={onClose}
      >
        <X size={16} />
      </button>
    </div>

    <!-- Main Content Grid -->
    <div class="grid grid-cols-1 md:grid-cols-12 gap-4 p-4 max-h-[80vh] overflow-y-auto">
      <!-- Left Column (Settings): 7 cols -->
      <div class="md:col-span-7 flex flex-col gap-3">
        <!-- Top Yazıcı & Kopyalar -->
        <div class="rounded-lg border border-zinc-300 bg-white p-3 dark:border-zinc-700 dark:bg-zinc-800/60 shadow-2xs space-y-2.5">
          <div class="flex items-center gap-2">
            <span class="w-14 font-medium text-zinc-700 dark:text-zinc-300">{$t("Yazıcı:")}</span>
            <select
              bind:value={printerName}
              class="flex-1 rounded border border-zinc-300 bg-white px-2 py-1 text-xs dark:border-zinc-600 dark:bg-zinc-800 font-medium"
            >
              {#if printerList.length > 0}
                {#each printerList as p}
                  <option value={p.name}>{printerLabel(p.name)} {p.is_default ? $t('(Varsayılan)') : ''}</option>
                {/each}
              {:else}
                <option value={DEFAULT_PRINTER}>{$t(DEFAULT_PRINTER)}</option>
                <option value="Microsoft Print to PDF">Microsoft Print to PDF</option>
              {/if}
            </select>
            <button
              class="rounded border border-zinc-300 px-2.5 py-1 text-xs bg-zinc-50 hover:bg-zinc-100 dark:border-zinc-600 dark:bg-zinc-700 font-medium flex items-center gap-1 text-zinc-700 dark:text-zinc-200 transition-colors shadow-2xs"
              on:click={openPropertiesDialog}
              title={$t("Resmi Windows/üretici yazıcı sürücüsü ayarlarını açar")}
            >
              <Settings size={12} class="text-zinc-500" />
              {$t("Yazıcı Özellikleri")}
            </button>
          </div>

          <div class="flex flex-wrap items-center gap-4 pt-1 border-t border-zinc-100 dark:border-zinc-700/60">
            <div class="flex items-center gap-1.5">
              <span class="font-medium text-zinc-700 dark:text-zinc-300">{$t("Kopyalar:")}</span>
              <input
                type="number"
                min="1"
                max="99"
                bind:value={copies}
                class="w-14 rounded border border-zinc-300 px-2 py-0.5 text-xs text-center dark:border-zinc-600 dark:bg-zinc-800 font-bold"
              />
            </div>
            {#if copies > 1}
              <label class="flex items-center gap-1.5 cursor-pointer">
                <input type="checkbox" bind:checked={collate} class="rounded accent-indigo-600" />
                <span>{$t("Harmanla (1,2,3... 1,2,3...)")}</span>
              </label>
            {/if}
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="checkbox" bind:checked={isGrayscale} class="rounded accent-indigo-600" />
              <span>{$t("Siyah-Beyaz Baskı (Gri Tonlama)")}</span>
            </label>
          </div>
        </div>

        <!-- Yazdırılacak Sayfalar -->
        <fieldset class="rounded-lg border border-zinc-300 bg-white p-3 dark:border-zinc-700 dark:bg-zinc-800/60 shadow-2xs">
          <legend class="px-1 font-semibold text-zinc-800 dark:text-zinc-200">{$t("Yazdırılacak Sayfalar")}</legend>
          <div class="flex items-center gap-4 mt-1">
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" bind:group={pageSelection} value="all" class="accent-indigo-600" />
              <span>{$t("Tümü ({n} sayfa)", { n: doc.pageCount })}</span>
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" bind:group={pageSelection} value="current" class="accent-indigo-600" />
              <span>{$t("Mevcut (s. {page})", { page: doc.currentPage })}</span>
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" bind:group={pageSelection} value="range" class="accent-indigo-600" />
              <span>{$t("Aralık:")}</span>
            </label>
            <input
              type="text"
              bind:value={pageRange}
              disabled={pageSelection !== "range"}
              class="w-28 rounded border border-zinc-300 px-2 py-0.5 text-xs dark:border-zinc-600 dark:bg-zinc-800 disabled:opacity-50 font-mono"
              placeholder={$t("Örn: 1-2, 4")}
            />
          </div>
          <div class="mt-2 text-[11px] text-zinc-500 dark:text-zinc-400">
            {$t("Kuyruğa gönderilecek:")} <strong class="text-zinc-800 dark:text-zinc-200">{$t("{n} sayfa", { n: targetPages.length })}</strong> {$t("({n} yaprak)", { n: totalSheets })}
          </div>
        </fieldset>

        <!-- Sayfa Boyutlandırma ve İşleme (Adobe & SumatraPDF stili sekmeler) -->
        <fieldset class="rounded-lg border border-zinc-300 bg-white p-3 dark:border-zinc-700 dark:bg-zinc-800/60 shadow-2xs space-y-2.5">
          <legend class="px-1 font-semibold text-zinc-800 dark:text-zinc-200 flex items-center gap-1">
            {$t("Sayfa Boyutlandırma ve İşleme")}
          </legend>

          <!-- Tab group [Boyut] [Çoklu] -->
          <div class="flex rounded border border-zinc-300 bg-zinc-100 p-0.5 dark:border-zinc-700 dark:bg-zinc-800 w-fit">
            {#each LAYOUT_TABS as [tab, label]}
              <button
                class="rounded px-3 py-1 font-medium transition-all {activeTab === tab ? 'bg-white shadow-xs dark:bg-zinc-700 text-zinc-900 dark:text-white font-bold' : 'text-zinc-600 dark:text-zinc-400 hover:text-zinc-900'}"
                on:click={() => (activeTab = tab)}
              >
                {$t(label)}
              </button>
            {/each}
          </div>

          <!-- Sizing Options Tab -->
          {#if activeTab === "size"}
            <div class="grid grid-cols-2 gap-2 pt-1">
              <label class="flex items-center gap-1.5 cursor-pointer">
                <input type="radio" bind:group={sizingMode} value="fit" class="accent-indigo-600" />
                <span>{$t("Sayfaya sığdır (Önerilen)")}</span>
              </label>
              <label class="flex items-center gap-1.5 cursor-pointer">
                <input type="radio" bind:group={sizingMode} value="actual" class="accent-indigo-600" />
                <span>{$t("Gerçek boyut (%100)")}</span>
              </label>
              <label class="flex items-center gap-1.5 cursor-pointer">
                <input type="radio" bind:group={sizingMode} value="shrink" class="accent-indigo-600" />
                <span>{$t("Büyük sayfaları daralt")}</span>
              </label>
              <div class="flex items-center gap-1.5">
                <label class="flex items-center gap-1.5 cursor-pointer">
                  <input type="radio" bind:group={sizingMode} value="custom" class="accent-indigo-600" />
                  <span>{$t("Özel Ölçek:")}</span>
                </label>
                <input
                  type="number"
                  min="25"
                  max="400"
                  bind:value={customScale}
                  disabled={sizingMode !== "custom"}
                  class="w-14 rounded border border-zinc-300 px-1 py-0.5 text-xs text-center dark:border-zinc-600 dark:bg-zinc-800 disabled:opacity-50 font-bold"
                />
                <span>%</span>
              </div>
            </div>
          {/if}

          <!-- Multiple (N-Up) Tab -->
          {#if activeTab === "multiple"}
            <div class="grid grid-cols-2 gap-3 pt-1 bg-zinc-50 dark:bg-zinc-800/40 p-2.5 rounded border border-zinc-200 dark:border-zinc-700">
              <div class="flex items-center gap-2">
                <span class="font-medium text-zinc-700 dark:text-zinc-300">{$t("Yaprak başına:")}</span>
                <select
                  bind:value={pagesPerSheet}
                  class="rounded border border-zinc-300 bg-white px-2 py-1 text-xs dark:border-zinc-600 dark:bg-zinc-800"
                >
                  <option value={2}>{$t("2 sayfa (1x2)")}</option>
                  <option value={4}>{$t("4 sayfa (2x2)")}</option>
                  <option value={6}>{$t("6 sayfa (2x3)")}</option>
                </select>
              </div>

              <div class="flex items-center gap-2">
                <span class="font-medium text-zinc-700 dark:text-zinc-300">{$t("Sıralama:")}</span>
                <select
                  bind:value={pageOrder}
                  class="rounded border border-zinc-300 bg-white px-2 py-1 text-xs dark:border-zinc-600 dark:bg-zinc-800"
                >
                  <option value="horizontal">{$t("Yatay (Soldan Sağa)")}</option>
                  <option value="vertical">{$t("Dikey (Yukarıdan Aşağı)")}</option>
                </select>
              </div>

              <label class="col-span-2 flex items-center gap-1.5 cursor-pointer pt-1">
                <input type="checkbox" bind:checked={printPageBorders} class="rounded accent-indigo-600" />
                <span>{$t("Sayfa kenarlıkları çiz (Kutucuklu ayrım)")}</span>
              </label>
            </div>
          {/if}

          <!-- Yönlendirme (Otomatik / Dikey / Yatay) -->
          <div class="flex items-center gap-4 pt-2 border-t border-zinc-100 dark:border-zinc-700/60">
            <span class="font-medium text-zinc-700 dark:text-zinc-300">{$t("Yönlendirme:")}</span>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" bind:group={orientation} value="auto" class="accent-indigo-600" />
              <span>{$t("Otomatik")}</span>
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" bind:group={orientation} value="portrait" class="accent-indigo-600" />
              <span>{$t("Dikey")}</span>
            </label>
            <label class="flex items-center gap-1.5 cursor-pointer">
              <input type="radio" bind:group={orientation} value="landscape" class="accent-indigo-600" />
              <span>{$t("Yatay")}</span>
            </label>
          </div>
        </fieldset>

        <!-- Açıklamalar & İşaretleyiciler -->
        <fieldset class="rounded-lg border border-zinc-300 bg-white p-3 dark:border-zinc-700 dark:bg-zinc-800/60 shadow-2xs">
          <legend class="px-1 font-semibold text-zinc-800 dark:text-zinc-200">{$t("Açıklamalar & İşaretleyiciler")}</legend>
          <div class="flex items-center justify-between gap-2 mt-1">
            <select
              bind:value={commentsMode}
              class="flex-1 rounded border border-zinc-300 bg-white px-2 py-1 text-xs dark:border-zinc-600 dark:bg-zinc-800 font-medium"
            >
              <option value="doc_and_marks">{$t("Belge ve Tüm İşaretleyiciler (Çizim, Sansür, İmza)")}</option>
              <option value="doc_only">{$t("Yalnızca Orijinal Belge (Çizimleri Gizle)")}</option>
              <option value="marks_only">{$t("Yalnızca İşaretleyiciler")}</option>
            </select>
          </div>
        </fieldset>
      </div>

      <!-- Right Column (Live Preview matching Adobe & SumatraPDF): 5 cols -->
      <div class="md:col-span-5 flex flex-col items-center justify-between rounded-lg border border-zinc-300 bg-white p-4 dark:border-zinc-700 dark:bg-zinc-800/60 shadow-2xs">
        <div class="flex w-full items-center justify-between text-xs text-zinc-600 dark:text-zinc-400 pb-2">
          <span>
            {#if activeTab === 'multiple'}
              {$t("Çoklu: {n} Sayfa / Yaprak", { n: pagesPerSheet })}
            {:else if sizingMode === 'custom'}
              {$t("Ölçek: %{scale}", { scale: customScale })}
            {:else if sizingMode === 'actual'}
              {$t("Ölçek: %100 (Gerçek)")}
            {:else if sizingMode === 'shrink'}
              {$t("Büyük sayfaları daralt")}
            {:else}
              {$t("Ölçek: Sayfaya Sığdır")}
            {/if}
          </span>
          <span class="font-medium text-zinc-800 dark:text-zinc-200">
            {$t(paperDimensions[paperSize]?.label || "A4")} ({currentDetectedLandscape ? $t('Yatay') : $t('Dikey')})
          </span>
        </div>

        <!-- Canvas Preview Area -->
        <div class="relative flex flex-1 items-center justify-center p-2 min-h-[300px] w-full bg-zinc-100/70 dark:bg-zinc-900/60 rounded border border-zinc-200 dark:border-zinc-700 overflow-hidden">
          <canvas
            bind:this={previewCanvas}
            class="max-h-[340px] max-w-full object-contain rounded shadow-md border border-zinc-300 bg-white dark:border-zinc-600 transition-all duration-200"
            style={isGrayscale ? "filter: grayscale(100%);" : ""}
          ></canvas>
          {#if isRenderingPreview}
            <div class="absolute inset-0 flex items-center justify-center bg-white/50 dark:bg-zinc-900/50 backdrop-blur-2xs">
              <span class="text-xs font-semibold text-zinc-700 dark:text-zinc-200">{$t("Baskı önizlemesi hazırlanıyor...")}</span>
            </div>
          {/if}
        </div>

        <!-- Preview Navigation Footer (Browses only the selected target pages) -->
        <div class="flex items-center justify-between w-full pt-3 mt-2 border-t border-zinc-200 dark:border-zinc-700">
          <button
            class="rounded border border-zinc-300 p-1 hover:bg-zinc-100 disabled:opacity-30 dark:border-zinc-600 dark:hover:bg-zinc-700"
            disabled={previewSheet <= 0}
            on:click={() => (previewTargetIndex = (previewSheet - 1) * pagesOnSheet)}
            title={$t("Önceki Sayfa")}
          >
            <ChevronLeft size={16} />
          </button>
          <span class="text-xs font-medium text-zinc-700 dark:text-zinc-300 text-center">
            {$t("Baskı Sayfası:")} <strong>{currentPreviewPageNum}</strong>
            <span class="text-zinc-400">({Math.min(previewSheet + 1, totalSheets)} / {totalSheets})</span>
          </span>
          <button
            class="rounded border border-zinc-300 p-1 hover:bg-zinc-100 disabled:opacity-30 dark:border-zinc-600 dark:hover:bg-zinc-700"
            disabled={previewSheet >= totalSheets - 1}
            on:click={() => (previewTargetIndex = (previewSheet + 1) * pagesOnSheet)}
            title={$t("Sonraki Sayfa")}
          >
            <ChevronRight size={16} />
          </button>
        </div>
      </div>
    </div>

    <!-- Bottom Action Bar -->
    <div class="flex items-center justify-end gap-2.5 border-t border-zinc-200 bg-white/80 px-4 py-2.5 dark:border-zinc-800 dark:bg-zinc-800/80 rounded-b-xl">
      <button
        class="rounded-lg bg-indigo-600 hover:bg-indigo-700 px-5 py-1.5 text-xs font-bold text-white shadow transition-all active:scale-95 disabled:opacity-50 flex items-center gap-1.5"
        on:click={handlePrint}
        disabled={isPrinting || targetPages.length === 0}
      >
        <Printer size={14} />
        {#if isPrinting}
          {$t("Yazıcıya Gönderiliyor...")}{printProgress ? ` ${printProgress.done}/${printProgress.total}` : ""}
        {:else}
          {$t("Yazdır")}
        {/if}
      </button>
      <button
        class="rounded-lg border border-zinc-300 bg-white hover:bg-zinc-100 px-4 py-1.5 text-xs font-semibold text-zinc-700 dark:border-zinc-600 dark:bg-zinc-700 dark:text-zinc-200 dark:hover:bg-zinc-600 transition-colors"
        on:click={onClose}
        disabled={isPrinting}
      >
        {$t("İptal")}
      </button>
    </div>
  </div>
</div>
