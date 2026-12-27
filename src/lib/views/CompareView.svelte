<script lang="ts">
  import { onMount, onDestroy, tick } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { listen } from "@tauri-apps/api/event";
  import {
    ArrowLeftRight, FileText, Play, Square, SlidersHorizontal,
    ChevronLeft, ChevronRight, ZoomIn, ZoomOut,
    Maximize2, MoveHorizontal, Link2, Unlink2, Layers, Flame,
    Eye, AlertTriangle,
    FolderOpen, RefreshCw, Columns2, RotateCcw,
  } from "@lucide/svelte";
  import ToolHeader from "../components/ToolHeader.svelte";
  import CompareSettingsDrawer from "../components/compare/CompareSettingsDrawer.svelte";
  import CompareResultsSidebar from "../components/compare/CompareResultsSidebar.svelte";
  import {
    comparePdfs, cancelComparison, exportComparisonReport,
    getPdfInfo, isPasswordError, baseName, fmtSize,
    type CompareMode, type CompareOptions, type ComparisonResult,
    type DiffChangeItem, type EnrichedPageData, type PageAlignment,
    type BoundingBox,
  } from "../api";
  import { errorText, locale, msg, t, tr } from "../i18n";
  import { openPdf, type PdfDocHandle } from "../pdf";
  import { pushToast, pendingFiles } from "../stores";
  import { logActivity } from "../activityStore";
  import { unlockPdfWithPrompt } from "../passwordPromptStore";
  import {
    ScrollSyncGuard,
    computeSyncedScrollTarget,
    filterChanges,
    computeFilteredSummary,
    navigateChangeIndex,
    computeCanvasVisualDiff,
    type FilterCategory,
    type VisualDisplayMode,
  } from "../compare/syncEngine";

  interface LoadedCompareDoc {
    path: string;
    name: string;
    pageCount: number;
    fileSize: number;
    version: string;
    handle: PdfDocHandle;
    password?: string;
  }

  let leftDoc: LoadedCompareDoc | null = null;
  let rightDoc: LoadedCompareDoc | null = null;
  let loadingLeft = false;
  let loadingRight = false;
  let leftError: unknown = null;
  let rightError: unknown = null;

  // Comparison state
  let comparing = false;
  /** Bumped by every start and stop, so a stopped comparison can tell that its result is unwanted. */
  let comparisonRun = 0;
  let progressPercent = 0;
  let progressStage = "";
  let comparisonResult: ComparisonResult | null = null;
  let allCombinedChanges: DiffChangeItem[] = [];
  let inspectedVisualPairs = new Set<string>();

  // Options & Settings
  let mode: CompareMode = "auto";
  let ignoreCase = false;
  let ignoreWhitespace = true;
  let normalizeHyphenation = true;
  let unicodeNormalization = true;
  let normalizeLigatures = true;
  let visualTolerance = 24;
  let ignoreAntialiasing = true;
  let showSettingsPanel = false;

  // Customizable highlight colors (consistent across both panes & legend)
  let colorDeleted = "#e11d48";   // Rose-600
  let colorAdded = "#059669";     // Emerald-600
  let colorModified = "#d97706";  // Amber-600
  let colorVisual = "#7c3aed";    // Violet-600

  // Viewer state
  let leftPage = 1;
  let rightPage = 1;
  let leftScale = 1.25;
  let rightScale = 1.25;
  let syncScroll = true;
  let syncZoom = true;
  let visualDisplayMode: VisualDisplayMode = "side_by_side";
  let overlayAlpha = 0.5;
  let quickFlipShowRight = false;

  // Filter & Navigation state
  let activeFilter: FilterCategory = "all";
  let searchQuery = "";
  let selectedChangeIndex = -1;

  // DOM refs
  let leftScrollContainer: HTMLDivElement | null = null;
  let rightScrollContainer: HTMLDivElement | null = null;
  let leftCanvas: HTMLCanvasElement | null = null;
  let rightCanvas: HTMLCanvasElement | null = null;
  let leftHighlightCanvas: HTMLCanvasElement | null = null;
  let rightHighlightCanvas: HTMLCanvasElement | null = null;
  let compositeCanvas: HTMLCanvasElement | null = null;

  // Bounded LRU Canvas Cache (max 12 rendered pages to protect memory on large PDFs)
  const MAX_CACHE_ENTRIES = 12;
  const renderCache = new Map<string, HTMLCanvasElement>();

  function getCachedRender(side: "L" | "R", page: number, scale: number): HTMLCanvasElement | undefined {
    const key = `${side}_${page}_${scale.toFixed(2)}`;
    const hit = renderCache.get(key);
    if (hit) {
      renderCache.delete(key);
      renderCache.set(key, hit);
    }
    return hit;
  }

  function setCachedRender(side: "L" | "R", page: number, scale: number, canvas: HTMLCanvasElement) {
    const key = `${side}_${page}_${scale.toFixed(2)}`;
    if (renderCache.has(key)) renderCache.delete(key);
    renderCache.set(key, canvas);
    while (renderCache.size > MAX_CACHE_ENTRIES) {
      const oldestKey = renderCache.keys().next().value;
      if (oldestKey) renderCache.delete(oldestKey);
    }
  }

  const scrollGuard = new ScrollSyncGuard();
  let unlistenProgress: (() => void) | null = null;

  // Handle dropped files from global drag-drop
  $: if ($pendingFiles && $pendingFiles.targetView === "compare") {
    const pdfs = $pendingFiles.paths.filter((p) => p.toLowerCase().endsWith(".pdf"));
    pendingFiles.set(null);
    if (pdfs.length >= 2) {
      loadDocument("left", pdfs[0]);
      loadDocument("right", pdfs[1]);
    } else if (pdfs.length === 1) {
      if (!leftDoc) loadDocument("left", pdfs[0]);
      else loadDocument("right", pdfs[0]);
    }
  }

  $: filteredChanges = filterChanges(allCombinedChanges, activeFilter, searchQuery, $t);
  $: filteredSummary = computeFilteredSummary(
    filteredChanges,
    comparisonResult?.alignments ?? [],
  );
  $: selectedChange =
    selectedChangeIndex >= 0 && selectedChangeIndex < filteredChanges.length
      ? filteredChanges[selectedChangeIndex]
      : null;

  // The search runs on the displayed language, so switching it can change the result list.
  let searchedLocale = $locale;
  $: if ($locale !== searchedLocale) {
    searchedLocale = $locale;
    if (searchQuery.trim()) selectFirstResult();
  }

  // Draws the marks for a new filter, search or selection. This has to be a reactive statement:
  // code that has just changed one of them still sees the old filteredChanges and selectedChange.
  $: if (filteredChanges || selectedChange) {
    drawHighlightOverlay("left");
    drawHighlightOverlay("right");
  }

  $: currentAlignment = (comparisonResult?.alignments ?? []).find(
    (a) => a.left_page === leftPage || a.right_page === rightPage,
  );

  onMount(async () => {
    try {
      unlistenProgress = await listen<{ current: number; total: number; percent: number; stage: string }>(
        "compare-progress",
        (ev) => {
          progressPercent = ev.payload.percent;
          progressStage = ev.payload.stage;
        },
      );
    } catch {}
  });

  onDestroy(() => {
    unlistenProgress?.();
    renderCache.clear();
    leftDoc?.handle.destroy().catch(() => {});
    rightDoc?.handle.destroy().catch(() => {});
  });

  function formatFriendlyError(err: unknown, translate = tr): string {
    const text = String(err || "");
    if (isPasswordError(err)) {
      return translate(msg("Bu PDF parola korumalıdır. Karşılaştırma öncesinde 'Şifrele' aracından şifresini kaldırın."));
    }
    if (text.toLowerCase().includes("empty")) {
      return translate(msg("Seçilen PDF dosyasında geçerli sayfa bulunamadı."));
    }
    return translate(msg("PDF dosyası açılamadı: {error}"), { error: translate(text) });
  }

  async function pickFile(side: "left" | "right") {
    const selected = await open({
      multiple: true,
      filters: [{ name: tr("PDF Belgeleri"), extensions: ["pdf"] }],
    });
    const paths = Array.isArray(selected)
      ? selected
      : typeof selected === "string" && selected
      ? [selected]
      : [];
    if (paths.length === 0) return;

    if (paths.length >= 2) {
      if (paths.length > 2) {
        pushToast(
          tr("En fazla 2 PDF karşılaştırılabilir. İlk seçilen 2 dosya (1. Eski, 2. Yeni) olarak yüklendi."),
          "info",
        );
      }
      await Promise.all([
        loadDocument("left", paths[0]),
        loadDocument("right", paths[1]),
      ]);
    } else {
      await loadDocument(side, paths[0]);
    }
  }

  async function resetCompareTool() {
    await stopComparison();
    if (leftDoc) {
      await leftDoc.handle.destroy().catch(() => {});
    }
    if (rightDoc) {
      await rightDoc.handle.destroy().catch(() => {});
    }

    leftDoc = null;
    rightDoc = null;
    loadingLeft = false;
    loadingRight = false;
    leftError = null;
    rightError = null;

    comparisonResult = null;
    allCombinedChanges = [];
    progressPercent = 0;
    progressStage = "";
    inspectedVisualPairs.clear();
    renderCache.clear();
    scrollGuard.reset();

    mode = "auto";
    ignoreCase = false;
    ignoreWhitespace = true;
    normalizeHyphenation = true;
    unicodeNormalization = true;
    normalizeLigatures = true;
    visualTolerance = 24;
    ignoreAntialiasing = true;
    showSettingsPanel = false;

    colorDeleted = "#e11d48";
    colorAdded = "#059669";
    colorModified = "#d97706";
    colorVisual = "#7c3aed";

    leftPage = 1;
    rightPage = 1;
    leftScale = 1.25;
    rightScale = 1.25;
    syncScroll = true;
    syncZoom = true;
    visualDisplayMode = "side_by_side";
    overlayAlpha = 0.5;
    quickFlipShowRight = false;

    activeFilter = "all";
    searchQuery = "";
    selectedChangeIndex = -1;

    for (const c of [leftCanvas, rightCanvas, leftHighlightCanvas, rightHighlightCanvas, compositeCanvas]) {
      if (c) {
        const ctx = c.getContext("2d");
        ctx?.clearRect(0, 0, c.width, c.height);
        c.width = 0;
        c.height = 0;
      }
    }
  }

  async function toggleSyncZoom() {
    syncZoom = !syncZoom;
    if (syncZoom) {
      leftScale = 1.25;
      rightScale = 1.25;
      await Promise.all([renderLeftPage(), renderRightPage()]);
    }
  }

  async function loadDocument(side: "left" | "right", path: string) {
    if (side === "left") {
      loadingLeft = true;
      leftError = null;
    } else {
      loadingRight = true;
      rightError = null;
    }

    try {
      const info = await getPdfInfo(path);
      let handle: PdfDocHandle;
      let password: string | undefined = undefined;

      if (info.encrypted) {
        const unlocked = await unlockPdfWithPrompt(path);
        if (!unlocked) {
          return;
        }
        password = unlocked.password;
        handle = await openPdf(path, unlocked.bytes);
      } else {
        try {
          handle = await openPdf(path);
        } catch (openErr: any) {
          if (isPasswordError(openErr)) {
            const unlocked = await unlockPdfWithPrompt(path);
            if (!unlocked) {
              return;
            }
            password = unlocked.password;
            handle = await openPdf(path, unlocked.bytes);
          } else {
            throw openErr;
          }
        }
      }

      const loaded: LoadedCompareDoc = {
        path,
        name: baseName(path),
        pageCount: handle.pageCount,
        fileSize: info.file_size_bytes,
        version: info.version,
        handle,
        password,
      };

      await stopComparison();
      const sidePrefix = side === "left" ? "L_" : "R_";
      for (const k of Array.from(renderCache.keys())) {
        if (k.startsWith(sidePrefix)) renderCache.delete(k);
      }
      comparisonResult = null;
      allCombinedChanges = [];
      selectedChangeIndex = -1;
      inspectedVisualPairs.clear();

      if (side === "left") {
        if (leftDoc) await leftDoc.handle.destroy().catch(() => {});
        leftDoc = loaded;
        leftPage = 1;
        await tick();
        await renderLeftPage();
      } else {
        if (rightDoc) await rightDoc.handle.destroy().catch(() => {});
        rightDoc = loaded;
        rightPage = 1;
        await tick();
        await renderRightPage();
      }
    } catch (e) {
      if (side === "left") leftError = e;
      else rightError = e;
      pushToast(formatFriendlyError(e), "error");
    } finally {
      if (side === "left") loadingLeft = false;
      else loadingRight = false;
    }
  }

  async function swapDocuments() {
    if (!leftDoc && !rightDoc) return;
    const tmpDoc = leftDoc;
    leftDoc = rightDoc;
    rightDoc = tmpDoc;

    const tmpPage = leftPage;
    leftPage = rightPage;
    rightPage = tmpPage;

    const tmpErr = leftError;
    leftError = rightError;
    rightError = tmpErr;

    renderCache.clear();
    await tick();
    await Promise.all([renderLeftPage(), renderRightPage()]);
    await repeatComparison();
  }

  async function extractEnrichedPages(doc: LoadedCompareDoc): Promise<EnrichedPageData[]> {
    const out: EnrichedPageData[] = [];
    // Extract pdf.js decoded spans for up to 80 pages so custom subset fonts are 100% decoded
    const limit = Math.min(doc.pageCount, 80);
    for (let p = 1; p <= limit; p++) {
      try {
        const items = await doc.handle.getPageTextItems(p);
        out.push({
          page: p,
          spans: items.map((it) => ({
            text: it.str,
            x: it.x,
            y: it.y,
            width: it.width,
            height: it.height,
            font_name: it.fontName ?? "",
            font_size: it.fontSize ?? it.height,
          })),
        });
      } catch {}
    }
    return out;
  }

  async function runComparison() {
    if (!leftDoc || !rightDoc || comparing) return;
    const run = ++comparisonRun;
    comparing = true;
    progressPercent = 2;
    progressStage = msg("Metin ve yapı katmanları hazırlanıyor…");
    selectedChangeIndex = -1;
    inspectedVisualPairs.clear();

    try {
      const options: CompareOptions = {
        mode,
        normalization: {
          ignore_case: ignoreCase,
          ignore_whitespace: ignoreWhitespace,
          normalize_hyphenation: normalizeHyphenation,
          unicode_normalization: unicodeNormalization,
          normalize_ligatures: normalizeLigatures,
        },
        visual_tolerance: visualTolerance,
        ignore_antialiasing: ignoreAntialiasing,
        min_page_similarity: 0.28,
        left_password: leftDoc.password ?? null,
        right_password: rightDoc.password ?? null,
      };

      const [leftEnriched, rightEnriched] = await Promise.all([
        extractEnrichedPages(leftDoc),
        extractEnrichedPages(rightDoc),
      ]);
      if (run !== comparisonRun) return;

      const res = await comparePdfs(
        leftDoc.path,
        rightDoc.path,
        options,
        leftEnriched,
        rightEnriched,
      );
      if (run !== comparisonRun) return;

      comparisonResult = res;
      allCombinedChanges = [...res.changes];

      await tick();
      await Promise.all([renderLeftPage(), renderRightPage()]);
      await runActivePairVisualAnalysis();
      if (run !== comparisonRun) return;

      if (allCombinedChanges.length > 0) {
        selectedChangeIndex = 0;
      }

      logActivity(
        [leftDoc.name, rightDoc.name],
        msg("PDF Karşılaştırıldı"),
        undefined,
        `${allCombinedChanges.length} fark tespit edildi`, // i18n-ignore: stored in the activity log
      );
      pushToast(
        allCombinedChanges.length === 0
          ? tr("İki PDF arasında anlamlı bir fark bulunamadı.")
          : tr("Karşılaştırma tamamlandı: {n} fark bulundu.", { n: allCombinedChanges.length }),
        "success",
      );
    } catch (e) {
      if (run !== comparisonRun) return;
      pushToast(tr("Karşılaştırma hatası: {error}", { error: errorText(e) }), "error");
    } finally {
      if (run === comparisonRun) comparing = false;
    }
  }

  async function stopComparison() {
    if (!comparing) return;
    comparisonRun++;
    comparing = false;
    await cancelComparison().catch(() => {});
  }

  /** For changes that make the current result, or the one being worked on, outdated. */
  async function repeatComparison() {
    if (!comparing && !comparisonResult) return;
    await stopComparison();
    await runComparison();
  }

  async function handleCancelComparison() {
    await stopComparison();
    pushToast(tr("Karşılaştırma iptal edildi."), "info");
  }

  async function renderLeftPage() {
    if (!leftDoc || !leftCanvas) return;
    const p = Math.max(1, Math.min(leftDoc.pageCount, leftPage));
    let rendered = getCachedRender("L", p, leftScale);
    if (!rendered) {
      rendered = await leftDoc.handle.renderPage(p, leftScale);
      setCachedRender("L", p, leftScale, rendered);
    }
    leftCanvas.width = rendered.width;
    leftCanvas.height = rendered.height;
    const ctx = leftCanvas.getContext("2d");
    if (ctx) ctx.drawImage(rendered, 0, 0);

    drawHighlightOverlay("left");
    updateCompositeView();
  }

  async function renderRightPage() {
    if (!rightDoc || !rightCanvas) return;
    const p = Math.max(1, Math.min(rightDoc.pageCount, rightPage));
    let rendered = getCachedRender("R", p, rightScale);
    if (!rendered) {
      rendered = await rightDoc.handle.renderPage(p, rightScale);
      setCachedRender("R", p, rightScale, rendered);
    }
    rightCanvas.width = rendered.width;
    rightCanvas.height = rendered.height;
    const ctx = rightCanvas.getContext("2d");
    if (ctx) ctx.drawImage(rendered, 0, 0);

    drawHighlightOverlay("right");
    updateCompositeView();
  }

  async function runActivePairVisualAnalysis() {
    if (!comparisonResult || !leftDoc || !rightDoc || !leftCanvas || !rightCanvas) return;
    if (mode === "text_only") return;

    const pairKey = `${leftPage}_${rightPage}_${visualTolerance}_${ignoreAntialiasing}`;
    const leftDims = await leftDoc.handle.getPageDimensions(leftPage);
    const rightDims = await rightDoc.handle.getPageDimensions(rightPage);

    // Exclude regions already covered by text diffs on this page pair when in Auto mode
    const excludeRects: BoundingBox[] =
      mode === "auto"
        ? allCombinedChanges
            .filter(
              (c) =>
                c.layer === "text" &&
                c.left_page === leftPage &&
                c.right_page === rightPage,
            )
            .flatMap((c) => [c.left_rect, c.right_rect].filter((r): r is BoundingBox => r !== null))
        : [];

    let analysisLeftCanvas = leftCanvas;
    let analysisRightCanvas = rightCanvas;
    if (Math.abs(leftScale - rightScale) > 0.01) {
      const baseScale = 1.25;
      const lp = Math.max(1, Math.min(leftDoc.pageCount, leftPage));
      const rp = Math.max(1, Math.min(rightDoc.pageCount, rightPage));
      let lRendered = getCachedRender("L", lp, baseScale);
      if (!lRendered) {
        lRendered = await leftDoc.handle.renderPage(lp, baseScale);
        setCachedRender("L", lp, baseScale, lRendered);
      }
      let rRendered = getCachedRender("R", rp, baseScale);
      if (!rRendered) {
        rRendered = await rightDoc.handle.renderPage(rp, baseScale);
        setCachedRender("R", rp, baseScale, rRendered);
      }
      analysisLeftCanvas = lRendered;
      analysisRightCanvas = rRendered;
    }

    const visualOut = computeCanvasVisualDiff(
      analysisLeftCanvas,
      analysisRightCanvas,
      [leftDims.width, leftDims.height],
      [rightDims.width, rightDims.height],
      visualTolerance,
      ignoreAntialiasing,
      excludeRects,
    );

    if (!inspectedVisualPairs.has(pairKey) && visualOut.regionsPt.length > 0) {
      inspectedVisualPairs.add(pairKey);
      // Avoid duplicating if structural image/vector changes already cover the exact same box
      const existingVisualRects = allCombinedChanges
        .filter((c) => c.left_page === leftPage && c.right_page === rightPage && c.layer !== "text")
        .flatMap((c) => [c.left_rect, c.right_rect].filter((r): r is BoundingBox => r !== null));

      const newItems: DiffChangeItem[] = [];
      for (const reg of visualOut.regionsPt) {
        const alreadyCovered = existingVisualRects.some((ex) => {
          const ix0 = Math.max(reg.x, ex.x);
          const iy0 = Math.max(reg.y, ex.y);
          const ix1 = Math.min(reg.x + reg.width, ex.x + ex.width);
          const iy1 = Math.min(reg.y + reg.height, ex.y + ex.height);
          if (ix1 <= ix0 || iy1 <= iy0) return false;
          const inter = (ix1 - ix0) * (iy1 - iy0);
          return inter / Math.max(1, Math.min(reg.width * reg.height, ex.width * ex.height)) >= 0.4;
        });
        if (!alreadyCovered) {
          newItems.push({
            id: `vis_px_${leftPage}_${rightPage}_${allCombinedChanges.length + newItems.length + 1}`,
            layer: "visual",
            category: "images_graphics",
            kind: "visual_region_diff",
            left_page: leftPage,
            right_page: rightPage,
            left_rect: reg,
            right_rect: reg,
            // Turkish like the texts of the Rust core; translated when displayed.
            title: `Görsel Fark Bölgesi (${Math.round(reg.width)}x${Math.round(reg.height)} pt)`, // i18n-ignore
            detail: `Sayfa ${leftPage} ↔ ${rightPage} üzerinde (${Math.round(reg.x)}, ${Math.round(reg.y)}) koordinatında piksel düzeyinde görsel fark tespit edildi.`, // i18n-ignore
            before_text: null,
            after_text: null,
            is_heuristic: false,
            confidence: 0.9,
          });
        }
      }

      if (newItems.length > 0) {
        allCombinedChanges = [...allCombinedChanges, ...newItems];
        if (comparisonResult) {
          comparisonResult.alignments = comparisonResult.alignments.map((a) =>
            a.left_page === leftPage && a.right_page === rightPage && a.status === "identical"
              ? { ...a, status: "modified" }
              : a,
          );
        }
      }
    }

    updateCompositeView(visualOut.heatmapCanvas);
  }

  function getChangeColor(c: DiffChangeItem): string {
    if (c.kind === "text_deleted" || c.kind === "image_deleted" || c.kind === "annotation_deleted" || c.kind === "form_field_deleted" || c.kind === "page_deleted") {
      return colorDeleted;
    }
    if (c.kind === "text_added" || c.kind === "image_added" || c.kind === "annotation_added" || c.kind === "form_field_added" || c.kind === "page_added") {
      return colorAdded;
    }
    if (c.layer === "visual") {
      return colorVisual;
    }
    return colorModified;
  }

  function hexToRgba(hex: string, alpha: number): string {
    const clean = hex.replace("#", "");
    const r = parseInt(clean.slice(0, 2), 16) || 0;
    const g = parseInt(clean.slice(2, 4), 16) || 0;
    const b = parseInt(clean.slice(4, 6), 16) || 0;
    return `rgba(${r}, ${g}, ${b}, ${alpha})`;
  }

  function drawHighlightOverlay(side: "left" | "right") {
    const baseCanvas = side === "left" ? leftCanvas : rightCanvas;
    const hlCanvas = side === "left" ? leftHighlightCanvas : rightHighlightCanvas;
    const scale = side === "left" ? leftScale : rightScale;
    const pageNum = side === "left" ? leftPage : rightPage;

    if (!baseCanvas || !hlCanvas) return;
    hlCanvas.width = baseCanvas.width;
    hlCanvas.height = baseCanvas.height;
    const ctx = hlCanvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, hlCanvas.width, hlCanvas.height);

    for (const c of filteredChanges) {
      const targetPage = side === "left" ? c.left_page : c.right_page;
      const rect = side === "left" ? c.left_rect : c.right_rect;
      if (targetPage !== pageNum || !rect) continue;

      const isSelected = selectedChange?.id === c.id;
      const col = getChangeColor(c);
      const x = rect.x * scale;
      const y = rect.y * scale;
      const w = Math.max(6, rect.width * scale);
      const h = Math.max(6, rect.height * scale);

      ctx.fillStyle = hexToRgba(col, isSelected ? 0.34 : 0.18);
      ctx.fillRect(x - 2, y - 2, w + 4, h + 4);

      ctx.strokeStyle = col;
      ctx.lineWidth = isSelected ? 2.8 : 1.5;
      if (isSelected) {
        ctx.setLineDash([]);
      } else {
        ctx.setLineDash([]);
      }
      ctx.strokeRect(x - 2, y - 2, w + 4, h + 4);
    }
  }

  function updateCompositeView(cachedHeatmap?: HTMLCanvasElement | null) {
    if (!compositeCanvas || !leftCanvas || !rightCanvas) return;
    if (visualDisplayMode === "side_by_side" || visualDisplayMode === "highlight") return;

    const w = Math.max(leftCanvas.width, rightCanvas.width);
    const h = Math.max(leftCanvas.height, rightCanvas.height);
    if (w <= 0 || h <= 0) return;

    compositeCanvas.width = w;
    compositeCanvas.height = h;
    const ctx = compositeCanvas.getContext("2d");
    if (!ctx) return;
    ctx.clearRect(0, 0, w, h);

    if (visualDisplayMode === "overlay") {
      ctx.globalAlpha = 1.0 - overlayAlpha;
      ctx.drawImage(leftCanvas, 0, 0);
      ctx.globalAlpha = overlayAlpha;
      ctx.drawImage(rightCanvas, 0, 0);
      ctx.globalAlpha = 1.0;
    } else if (visualDisplayMode === "quick_flip") {
      ctx.drawImage(quickFlipShowRight ? rightCanvas : leftCanvas, 0, 0);
    } else if (visualDisplayMode === "heatmap") {
      ctx.globalAlpha = 0.35;
      ctx.drawImage(rightCanvas, 0, 0);
      ctx.globalAlpha = 1.0;
      const hm =
        cachedHeatmap !== undefined
          ? cachedHeatmap
          : computeCanvasVisualDiff(
              leftCanvas,
              rightCanvas,
              [leftCanvas.width / leftScale, leftCanvas.height / leftScale],
              [rightCanvas.width / rightScale, rightCanvas.height / rightScale],
              visualTolerance,
              ignoreAntialiasing,
            ).heatmapCanvas;
      if (hm) {
        ctx.drawImage(hm, 0, 0);
      }
    }
  }

  function handleCanvasClick(side: "left" | "right", e: MouseEvent) {
    const hlCanvas = side === "left" ? leftHighlightCanvas : rightHighlightCanvas;
    const scale = side === "left" ? leftScale : rightScale;
    const pageNum = side === "left" ? leftPage : rightPage;
    if (!hlCanvas) return;

    const rect = hlCanvas.getBoundingClientRect();
    const ptX = (e.clientX - rect.left) / scale;
    const ptY = (e.clientY - rect.top) / scale;

    const hitIdx = filteredChanges.findIndex((c) => {
      const targetPage = side === "left" ? c.left_page : c.right_page;
      const box = side === "left" ? c.left_rect : c.right_rect;
      if (targetPage !== pageNum || !box) return false;
      return (
        ptX >= box.x - 4 &&
        ptX <= box.x + box.width + 4 &&
        ptY >= box.y - 4 &&
        ptY <= box.y + box.height + 4
      );
    });

    if (hitIdx !== -1) {
      selectChange(hitIdx);
    }
  }

  async function setLeftPageNumber(p: number) {
    if (!leftDoc) return;
    const next = Math.max(1, Math.min(leftDoc.pageCount, p));
    if (next === leftPage) return;
    leftPage = next;
    await renderLeftPage();

    if (syncScroll && comparisonResult) {
      const target = computeSyncedScrollTarget("left", leftPage, 0, 0, true, comparisonResult.alignments);
      if (target && rightDoc && target.targetPage !== rightPage) {
        rightPage = Math.max(1, Math.min(rightDoc.pageCount, target.targetPage));
        await renderRightPage();
      }
    }
    await runActivePairVisualAnalysis();
  }

  async function setRightPageNumber(p: number) {
    if (!rightDoc) return;
    const next = Math.max(1, Math.min(rightDoc.pageCount, p));
    if (next === rightPage) return;
    rightPage = next;
    await renderRightPage();

    if (syncScroll && comparisonResult) {
      const target = computeSyncedScrollTarget("right", rightPage, 0, 0, true, comparisonResult.alignments);
      if (target && leftDoc && target.targetPage !== leftPage) {
        leftPage = Math.max(1, Math.min(leftDoc.pageCount, target.targetPage));
        await renderLeftPage();
      }
    }
    await runActivePairVisualAnalysis();
  }

  function handlePaneScroll(side: "left" | "right") {
    if (!syncScroll) return;
    const srcEl = side === "left" ? leftScrollContainer : rightScrollContainer;
    const dstEl = side === "left" ? rightScrollContainer : leftScrollContainer;
    if (!srcEl || !dstEl) return;

    if (!scrollGuard.canProcessScroll(side, syncScroll)) {
      return;
    }

    const maxScrollY = Math.max(1, srcEl.scrollHeight - srcEl.clientHeight);
    const maxScrollX = Math.max(1, srcEl.scrollWidth - srcEl.clientWidth);
    const relY = srcEl.scrollTop / maxScrollY;
    const relX = srcEl.scrollLeft / maxScrollX;

    if (comparisonResult && comparisonResult.alignments.length > 0) {
      const srcPage = side === "left" ? leftPage : rightPage;
      const syncTarget = computeSyncedScrollTarget(
        side,
        srcPage,
        relY,
        relX,
        syncScroll,
        comparisonResult.alignments,
      );
      if (syncTarget) {
        if (side === "left" && rightDoc && syncTarget.targetPage !== rightPage) {
          rightPage = Math.max(1, Math.min(rightDoc.pageCount, syncTarget.targetPage));
          renderRightPage();
        } else if (side === "right" && leftDoc && syncTarget.targetPage !== leftPage) {
          leftPage = Math.max(1, Math.min(leftDoc.pageCount, syncTarget.targetPage));
          renderLeftPage();
        }
      }
    }

    const dstMaxY = Math.max(0, dstEl.scrollHeight - dstEl.clientHeight);
    const dstMaxX = Math.max(0, dstEl.scrollWidth - dstEl.clientWidth);
    dstEl.scrollTop = relY * dstMaxY;
    dstEl.scrollLeft = relX * dstMaxX;
  }

  async function changePaneZoom(side: "left" | "right", delta: number) {
    if (side === "left" || syncZoom) {
      leftScale = Math.round(Math.max(0.4, Math.min(3.0, leftScale + delta)) * 100) / 100;
    }
    if (side === "right" || syncZoom) {
      rightScale = Math.round(Math.max(0.4, Math.min(3.0, rightScale + delta)) * 100) / 100;
    }
    await Promise.all([renderLeftPage(), renderRightPage()]);
  }

  async function fitPaneWidth(side: "left" | "right") {
    const container = side === "left" ? leftScrollContainer : rightScrollContainer;
    const doc = side === "left" ? leftDoc : rightDoc;
    const page = side === "left" ? leftPage : rightPage;
    if (!container || !doc) return;
    const dims = await doc.handle.getPageDimensions(page);
    const next = Math.round(Math.max(0.4, Math.min(3.0, (container.clientWidth - 32) / dims.width)) * 100) / 100;
    if (side === "left" || syncZoom) leftScale = next;
    if (side === "right" || syncZoom) rightScale = next;
    await Promise.all([renderLeftPage(), renderRightPage()]);
  }

  async function fitPanePage(side: "left" | "right") {
    const container = side === "left" ? leftScrollContainer : rightScrollContainer;
    const doc = side === "left" ? leftDoc : rightDoc;
    const page = side === "left" ? leftPage : rightPage;
    if (!container || !doc) return;
    const dims = await doc.handle.getPageDimensions(page);
    const scaleW = (container.clientWidth - 32) / dims.width;
    const scaleH = (container.clientHeight - 32) / dims.height;
    const next = Math.round(Math.max(0.4, Math.min(3.0, Math.min(scaleW, scaleH))) * 100) / 100;
    if (side === "left" || syncZoom) leftScale = next;
    if (side === "right" || syncZoom) rightScale = next;
    await Promise.all([renderLeftPage(), renderRightPage()]);
  }

  async function selectChange(index: number) {
    if (index < 0 || index >= filteredChanges.length) return;
    selectedChangeIndex = index;
    const item = filteredChanges[index];

    if (item.left_page !== null && leftDoc && item.left_page !== leftPage) {
      leftPage = Math.max(1, Math.min(leftDoc.pageCount, item.left_page));
      await renderLeftPage();
    }

    if (item.right_page !== null && rightDoc && item.right_page !== rightPage) {
      rightPage = Math.max(1, Math.min(rightDoc.pageCount, item.right_page));
      await renderRightPage();
    }

    // Scroll both panes to center the change bounding box without triggering sync feedback
    scrollGuard.markProgrammaticScroll("left");
    if (item.left_rect && leftScrollContainer) {
      const targetY = item.left_rect.y * leftScale - leftScrollContainer.clientHeight * 0.35;
      leftScrollContainer.scrollTo({ top: Math.max(0, targetY), behavior: "smooth" });
    }
    if (item.right_rect && rightScrollContainer) {
      const targetY = item.right_rect.y * rightScale - rightScrollContainer.clientHeight * 0.35;
      rightScrollContainer.scrollTo({ top: Math.max(0, targetY), behavior: "smooth" });
    }
  }

  /** Call after changing the filter or the search. */
  async function selectFirstResult() {
    await tick(); // until then filteredChanges is the previous list
    selectedChangeIndex = filteredChanges.length > 0 ? 0 : -1;
  }

  async function stepChange(dir: "first" | "prev" | "next") {
    const nextIdx = navigateChangeIndex(selectedChangeIndex, filteredChanges.length, dir);
    if (nextIdx !== -1) {
      await selectChange(nextIdx);
    }
  }

  async function handleExportReport(format: "json" | "csv" | "html") {
    if (!comparisonResult) return;
    const output = await save({
      filters: [{ name: format.toUpperCase(), extensions: [format] }],
      defaultPath: tr("karsilastirma_raporu.{format}", { format }),
    });
    if (!output) return;
    try {
      const exportPayload: ComparisonResult = {
        ...comparisonResult,
        changes: filteredChanges,
        summary: filteredSummary,
      };
      await exportComparisonReport(exportPayload, output, format);
      pushToast(tr("Rapor dışa aktarıldı: {name}", { name: baseName(output) }), "success", {
        label: tr("Klasöre Git"),
        path: output,
      });
    } catch (e) {
      pushToast(tr("Rapor dışa aktarma hatası: {error}", { error: errorText(e) }), "error");
    }
  }

  const filterButtons: { id: FilterCategory; label: string }[] = [
    { id: "all", label: msg("Tüm Farklar") },
    { id: "text", label: msg("Metin") },
    { id: "formatting", label: msg("Biçim & Yerleşim") },
    { id: "images_graphics", label: msg("Görsel & Grafik") },
    { id: "annotations", label: msg("Anotasyon") },
    { id: "forms", label: msg("Form Alanları") },
    { id: "header_footer", label: msg("Üst/Altbilgi") },
    { id: "background", label: msg("Arka Plan") },
    { id: "pages", label: msg("Sayfa Yapısı") },
  ];
</script>

<div class="flex h-full flex-col gap-3">
  <ToolHeader
    title={$t("PDF Karşılaştır")}
    description={$t("Metin, görsel ve belge yapısı farklarını 3 ayrık katmanda %100 çevrimdışı analiz edin")}
  >
    <div class="flex flex-wrap items-center gap-2">
      <!-- Sıfırla Butonu -->
      <button
        type="button"
        class="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-3 py-1.5 text-xs font-semibold text-white shadow-sm transition-colors hover:bg-rose-500 active:scale-95 cursor-pointer"
        on:click={resetCompareTool}
        title={$t("Seçilen dosyaları ve karşılaştırma ekranını ilk haline sıfırla")}
      >
        <RotateCcw size={13} /> {$t("Sıfırla")}
      </button>

      <!-- Karşılaştırma Modu -->
      <select
        bind:value={mode}
        on:change={repeatComparison}
        class="rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-xs font-medium text-zinc-700 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200"
        title={$t("Karşılaştırma Modu")}
      >
        <option value="auto">{$t("Otomatik (Metin + Görsel + Yapı)")}</option>
        <option value="text_only">{$t("Yalnızca Metin Farkları")}</option>
        <option value="visual_only">{$t("Görsel Karşılaştırma")}</option>
        <option value="content_structure">{$t("İçerik ve Biçim Karşılaştırması")}</option>
      </select>

      <!-- Normalizasyon & Renk Ayarları -->
      <button
        type="button"
        class="inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors
          {showSettingsPanel
            ? 'border-indigo-500 bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300'
            : 'border-zinc-200 bg-white text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300'}"
        on:click={() => (showSettingsPanel = !showSettingsPanel)}
      >
        <SlidersHorizontal size={14} /> {$t("Ayarlar")}
      </button>

      <!-- Yer Değiştir (Swap) -->
      <button
        type="button"
        disabled={!leftDoc && !rightDoc}
        class="inline-flex items-center gap-1.5 rounded-lg border border-zinc-200 bg-white px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-40 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300"
        on:click={swapDocuments}
        title={$t("Referans ve Karşılaştırılan PDF'lerin yerini değiştir")}
      >
        <ArrowLeftRight size={14} /> {$t("Yer Değiştir")}
      </button>

      {#if comparing}
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-3 py-1.5 text-xs font-semibold text-white shadow-sm hover:bg-rose-500"
          on:click={handleCancelComparison}
        >
          <Square size={13} /> {$t("İptal ({percent}%)", { percent: progressPercent })}
        </button>
      {:else}
        <button
          type="button"
          disabled={!leftDoc || !rightDoc}
          class="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-semibold text-white shadow-sm hover:bg-indigo-500 disabled:opacity-40"
          on:click={runComparison}
        >
          <Play size={13} /> {$t("Karşılaştır")}
        </button>
      {/if}
    </div>
  </ToolHeader>

  <!-- Normalizasyon ve Renk Ayarları Çekmecesi -->
  {#if showSettingsPanel}
    <CompareSettingsDrawer
      bind:ignoreCase
      bind:ignoreWhitespace
      bind:normalizeHyphenation
      bind:unicodeNormalization
      bind:normalizeLigatures
      bind:ignoreAntialiasing
      bind:visualTolerance
      bind:colorDeleted
      bind:colorAdded
      bind:colorModified
      bind:colorVisual
      onColorChange={() => {
        drawHighlightOverlay("left");
        drawHighlightOverlay("right");
      }}
    />
  {/if}

  <!-- İlerleme Çubuğu -->
  {#if comparing}
    <div class="rounded-xl border border-indigo-200 bg-indigo-50/70 px-4 py-2.5 dark:border-indigo-900/60 dark:bg-indigo-950/40">
      <div class="mb-1 flex items-center justify-between text-xs font-medium text-indigo-700 dark:text-indigo-300">
        <span>{progressStage ? $t(progressStage) : $t("Karşılaştırılıyor…")}</span>
        <span>{$t("%{percent}", { percent: progressPercent })}</span>
      </div>
      <div class="h-1.5 w-full overflow-hidden rounded-full bg-indigo-200 dark:bg-indigo-900">
        <div class="h-full bg-indigo-600 transition-all duration-150" style="width: {progressPercent}%"></div>
      </div>
    </div>
  {/if}

  <!-- Dosya Seçim Kartları & Senkronizasyon / Görünüm Kontrolleri -->
  <div class="grid grid-cols-1 gap-2.5 lg:grid-cols-12">
    <!-- Sol Dosya Kartı -->
    <div class="flex items-center justify-between gap-2 rounded-xl border border-zinc-200 bg-white px-3 py-2 dark:border-zinc-800 dark:bg-zinc-900 lg:col-span-4">
      <div class="flex min-w-0 items-center gap-2.5">
        <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-rose-50 text-rose-600 dark:bg-rose-950/60 dark:text-rose-400">
          <FileText size={16} />
        </div>
        <div class="min-w-0">
          <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">{$t("1. Referans / Eski PDF")}</p>
          {#if loadingLeft}
            <p class="text-xs text-zinc-500">{$t("Yükleniyor…")}</p>
          {:else if leftDoc}
            <p class="truncate text-xs font-semibold text-zinc-800 dark:text-zinc-100" title={leftDoc.path}>{leftDoc.name}</p>
            <p class="text-[11px] text-zinc-400">{$t("{n} sayfa", { n: leftDoc.pageCount })} · {fmtSize(leftDoc.fileSize)}</p>
          {:else}
            <p class="text-xs text-zinc-400">{$t("Dosya seçilmedi")}</p>
          {/if}
        </div>
      </div>
      <button
        type="button"
        class="shrink-0 inline-flex items-center gap-1 rounded-lg border border-zinc-200 px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:text-zinc-300 dark:hover:bg-zinc-800"
        on:click={() => pickFile("left")}
      >
        <FolderOpen size={13} /> {leftDoc ? $t("Değiştir") : $t("PDF Seç")}
      </button>
    </div>

    <!-- Orta Senkronizasyon ve Görsel İnceleme Modu Araç Çubuğu -->
    <div class="flex flex-wrap items-center justify-center gap-1.5 rounded-xl border border-zinc-200 bg-white px-3 py-2 dark:border-zinc-800 dark:bg-zinc-900 lg:col-span-4">
      <button
        type="button"
        class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-colors
          {syncScroll
            ? 'bg-indigo-600 text-white'
            : 'bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300'}"
        on:click={() => {
          syncScroll = !syncScroll;
          scrollGuard.reset();
        }}
        title={$t("Senkronize Kaydırma: Açık olduğunda iki bölme eşleşen sayfaları birlikte takip eder")}
      >
        {#if syncScroll}<Link2 size={13} />{:else}<Unlink2 size={13} />{/if}
        <span>{syncScroll ? $t("Senkron Kaydırma") : $t("Bağımsız Kaydırma")}</span>
      </button>

      <button
        type="button"
        class="inline-flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-colors
          {syncZoom
            ? 'bg-indigo-100 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300'
            : 'bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400'}"
        on:click={toggleSyncZoom}
        title={$t("Yakınlaştırmayı Senkronize Et (Açıldığında yakınlaştırmayı %125'te eşitler)")}
      >
        <span>{$t("Senkron Zoom")}</span>
      </button>

      <div class="h-4 w-px bg-zinc-200 dark:bg-zinc-700"></div>

      <!-- Görsel İnceleme Gösterim Yöntemi -->
      <div class="inline-flex items-center rounded-lg bg-zinc-100 p-0.5 text-[11px] dark:bg-zinc-800">
        <button
          type="button"
          class="rounded-md px-2 py-1 font-medium {visualDisplayMode === 'side_by_side' ? 'bg-white text-zinc-900 shadow-sm dark:bg-zinc-700 dark:text-white' : 'text-zinc-500'}"
          on:click={() => (visualDisplayMode = "side_by_side")}
          title={$t("Yan Yana Görüntüleme ve Fark Vurgulama")}
        >
          <Columns2 size={12} class="inline mr-0.5" /> {$t("Yan Yana")}
        </button>
        <button
          type="button"
          class="rounded-md px-2 py-1 font-medium {visualDisplayMode === 'overlay' ? 'bg-white text-zinc-900 shadow-sm dark:bg-zinc-700 dark:text-white' : 'text-zinc-500'}"
          on:click={() => {
            visualDisplayMode = "overlay";
            tick().then(() => updateCompositeView());
          }}
          title={$t("Saydamlık Ayarlı Üst Üste Bindirme (Overlay)")}
        >
          <Layers size={12} class="inline mr-0.5" /> Overlay
        </button>
        <button
          type="button"
          class="rounded-md px-2 py-1 font-medium {visualDisplayMode === 'heatmap' ? 'bg-white text-zinc-900 shadow-sm dark:bg-zinc-700 dark:text-white' : 'text-zinc-500'}"
          on:click={() => {
            visualDisplayMode = "heatmap";
            tick().then(() => updateCompositeView());
          }}
          title={$t("Fark / Isı Haritası (Difference Map)")}
        >
          <Flame size={12} class="inline mr-0.5" /> {$t("Isı Haritası")}
        </button>
        <button
          type="button"
          class="rounded-md px-2 py-1 font-medium {visualDisplayMode === 'quick_flip' ? 'bg-white text-zinc-900 shadow-sm dark:bg-zinc-700 dark:text-white' : 'text-zinc-500'}"
          on:click={() => {
            visualDisplayMode = "quick_flip";
            tick().then(() => updateCompositeView());
          }}
          title={$t("İki Görünüm Arasında Hızlı Geçiş")}
        >
          <Eye size={12} class="inline mr-0.5" /> {$t("Geçiş")}
        </button>
      </div>
    </div>

    <!-- Sağ Dosya Kartı -->
    <div class="flex items-center justify-between gap-2 rounded-xl border border-zinc-200 bg-white px-3 py-2 dark:border-zinc-800 dark:bg-zinc-900 lg:col-span-4">
      <div class="flex min-w-0 items-center gap-2.5">
        <div class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-emerald-50 text-emerald-600 dark:bg-emerald-950/60 dark:text-emerald-400">
          <FileText size={16} />
        </div>
        <div class="min-w-0">
          <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">{$t("2. Karşılaştırılan / Yeni PDF")}</p>
          {#if loadingRight}
            <p class="text-xs text-zinc-500">{$t("Yükleniyor…")}</p>
          {:else if rightDoc}
            <p class="truncate text-xs font-semibold text-zinc-800 dark:text-zinc-100" title={rightDoc.path}>{rightDoc.name}</p>
            <p class="text-[11px] text-zinc-400">{$t("{n} sayfa", { n: rightDoc.pageCount })} · {fmtSize(rightDoc.fileSize)}</p>
          {:else}
            <p class="text-xs text-zinc-400">{$t("Dosya seçilmedi")}</p>
          {/if}
        </div>
      </div>
      <button
        type="button"
        class="shrink-0 inline-flex items-center gap-1 rounded-lg border border-zinc-200 px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:text-zinc-300 dark:hover:bg-zinc-800"
        on:click={() => pickFile("right")}
      >
        <FolderOpen size={13} /> {rightDoc ? $t("Değiştir") : $t("PDF Seç")}
      </button>
    </div>
  </div>

  {#if leftError !== null || rightError !== null}
    <div class="flex items-center gap-2 rounded-xl border border-rose-300 bg-rose-50 px-3.5 py-2 text-xs text-rose-700 dark:border-rose-900 dark:bg-rose-950/50 dark:text-rose-300">
      <AlertTriangle size={15} class="shrink-0" />
      <span>{formatFriendlyError(leftError ?? rightError, $t)}</span>
    </div>
  {/if}

  <!-- Ana Çalışma Alanı: Sol/Sağ PDF Bölmeleri + Sağ Sonuç/Filtre Paneli -->
  <div class="flex min-h-0 flex-1 gap-3 overflow-hidden">
    <!-- Görüntüleme Alanı -->
    <div class="flex min-w-0 flex-1 flex-col gap-2 overflow-hidden">
      {#if visualDisplayMode === "overlay" || visualDisplayMode === "heatmap" || visualDisplayMode === "quick_flip"}
        <!-- Birleşik Görsel Analiz Tuvali (Overlay / Heatmap / Hızlı Geçiş) -->
        <div class="flex items-center justify-between rounded-xl border border-zinc-200 bg-white px-3 py-1.5 text-xs dark:border-zinc-800 dark:bg-zinc-900">
          <div class="flex items-center gap-3">
            <span class="font-semibold text-indigo-600 dark:text-indigo-400">
              {visualDisplayMode === "overlay"
                ? $t("Saydamlık Ayarlı Üst Üste Bindirme")
                : visualDisplayMode === "heatmap"
                ? $t("Piksel Fark / Isı Haritası")
                : $t("Hızlı Geçiş Modu")}
            </span>
            <span class="text-zinc-500">{$t("Sol Sayfa #{left} ↔ Sağ Sayfa #{right}", { left: leftPage, right: rightPage })}</span>
          </div>

          {#if visualDisplayMode === "overlay"}
            <div class="flex items-center gap-2">
              <span class="text-zinc-500">{$t("Referans (%0)")}</span>
              <input
                type="range"
                min="0"
                max="1"
                step="0.05"
                bind:value={overlayAlpha}
                on:input={() => updateCompositeView()}
                class="w-36"
              />
              <span class="text-zinc-500">{$t("Yeni (%100)")}</span>
            </div>
          {:else if visualDisplayMode === "quick_flip"}
            <button
              type="button"
              class="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1 text-xs font-semibold text-white"
              on:click={() => {
                quickFlipShowRight = !quickFlipShowRight;
                updateCompositeView();
              }}
            >
              <RefreshCw size={12} />
              {quickFlipShowRight
                ? $t("Şu An Gösterilen: Yeni PDF (Sayfa {page}) — Geçiş Yap", { page: rightPage })
                : $t("Şu An Gösterilen: Referans PDF (Sayfa {page}) — Geçiş Yap", { page: leftPage })}
            </button>
          {/if}
        </div>

        <div class="flex flex-1 items-start overflow-auto rounded-xl border border-zinc-200 bg-zinc-200/60 p-4 dark:border-zinc-800 dark:bg-zinc-950">
          <canvas bind:this={compositeCanvas} class="mx-auto rounded bg-white shadow-lg"></canvas>
        </div>
      {/if}

      <!-- Yan Yana İki Bağımsız PDF Bölmesi (Overlay modunda gizli kalıp arka planda render üretir) -->
      <div
        class="grid min-h-0 flex-1 grid-cols-1 gap-3 md:grid-cols-2
          {visualDisplayMode !== 'side_by_side' && visualDisplayMode !== 'highlight' ? 'hidden' : ''}"
      >
        <!-- SOL BÖLME (Referans PDF) -->
        <div class="flex min-h-0 flex-col overflow-hidden rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
          <!-- Sol Bölme Kontrolleri -->
          <div class="flex flex-wrap items-center justify-between gap-1 border-b border-zinc-200 px-2.5 py-1.5 text-xs dark:border-zinc-800">
            <div class="flex items-center gap-1">
              <button
                type="button"
                disabled={!leftDoc || leftPage <= 1}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => setLeftPageNumber(leftPage - 1)}
                title={$t("Önceki Sayfa")}
              >
                <ChevronLeft size={14} />
              </button>
              <input
                type="number"
                min="1"
                max={leftDoc?.pageCount ?? 1}
                value={leftPage}
                disabled={!leftDoc}
                on:change={(e) => setLeftPageNumber(parseInt(e.currentTarget.value, 10) || 1)}
                class="w-12 rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 text-center text-xs dark:border-zinc-700 dark:bg-zinc-800"
              />
              <span class="text-zinc-400">/ {leftDoc?.pageCount ?? 0}</span>
              <button
                type="button"
                disabled={!leftDoc || leftPage >= leftDoc.pageCount}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => setLeftPageNumber(leftPage + 1)}
                title={$t("Sonraki Sayfa")}
              >
                <ChevronRight size={14} />
              </button>
            </div>

            {#if currentAlignment && currentAlignment.left_page === leftPage}
              <span class="rounded-full bg-zinc-100 px-2 py-0.5 text-[10px] font-medium text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">
                {#if currentAlignment.status === "deleted"}
                  {$t("Silinen Sayfa")}
                {:else if currentAlignment.status === "moved"}
                  {$t("Taşındı → Sağ #{page}", { page: currentAlignment.right_page ?? "" })}
                {:else if currentAlignment.right_page}
                  {$t("Eşleşen: Sağ #{page} (%{percent})", {
                    page: currentAlignment.right_page,
                    percent: Math.round(currentAlignment.similarity * 100),
                  })}
                {/if}
              </span>
            {/if}

            <div class="flex items-center gap-0.5">
              <button
                type="button"
                disabled={!leftDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => changePaneZoom("left", -0.2)}
                title={$t("Uzaklaştır")}
              >
                <ZoomOut size={14} />
              </button>
              <span class="w-11 text-center font-mono text-[11px]">{$t("%{percent}", { percent: Math.round(leftScale * 100) })}</span>
              <button
                type="button"
                disabled={!leftDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => changePaneZoom("left", 0.2)}
                title={$t("Yakınlaştır")}
              >
                <ZoomIn size={14} />
              </button>
              <button
                type="button"
                disabled={!leftDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => fitPaneWidth("left")}
                title={$t("Genişliğe Sığdır")}
              >
                <MoveHorizontal size={13} />
              </button>
              <button
                type="button"
                disabled={!leftDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => fitPanePage("left")}
                title={$t("Sayfaya Sığdır")}
              >
                <Maximize2 size={13} />
              </button>
            </div>
          </div>

          <!-- Sol Tuval Kaydırma Alanı -->
          <div
            bind:this={leftScrollContainer}
            on:scroll={() => handlePaneScroll("left")}
            class="flex flex-1 items-start overflow-auto bg-zinc-100/80 p-3 dark:bg-zinc-950/60"
          >
            {#if leftDoc}
              <div class="relative mx-auto inline-block shadow-md">
                <canvas bind:this={leftCanvas} class="block bg-white"></canvas>
                <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
                <canvas
                  bind:this={leftHighlightCanvas}
                  on:click={(e) => handleCanvasClick("left", e)}
                  class=" absolute inset-0 cursor-pointer"
                ></canvas>
              </div>
            {:else}
              <button
                type="button"
                on:click={() => pickFile("left")}
                class="flex h-full w-full cursor-pointer flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed border-zinc-300/80 bg-white/40 p-6 text-center text-xs text-zinc-400 transition-all hover:border-indigo-400 hover:bg-indigo-50/40 hover:text-indigo-600 dark:border-zinc-800 dark:bg-zinc-900/30 dark:hover:border-indigo-500/60 dark:hover:bg-indigo-950/20 dark:hover:text-indigo-300"
                title={$t("Referans (Eski) PDF dosyasını seçmek için tıklayın")}
              >
                <FileText size={32} class="opacity-50" />
                <p class="font-medium">{$t("Referans (Eski) PDF dosyasını seçin veya buraya sürükleyin")}</p>
              </button>
            {/if}
          </div>
        </div>

        <!-- SAĞ BÖLME (Karşılaştırılan PDF) -->
        <div class="flex min-h-0 flex-col overflow-hidden rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
          <!-- Sağ Bölme Kontrolleri -->
          <div class="flex flex-wrap items-center justify-between gap-1 border-b border-zinc-200 px-2.5 py-1.5 text-xs dark:border-zinc-800">
            <div class="flex items-center gap-1">
              <button
                type="button"
                disabled={!rightDoc || rightPage <= 1}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => setRightPageNumber(rightPage - 1)}
                title={$t("Önceki Sayfa")}
              >
                <ChevronLeft size={14} />
              </button>
              <input
                type="number"
                min="1"
                max={rightDoc?.pageCount ?? 1}
                value={rightPage}
                disabled={!rightDoc}
                on:change={(e) => setRightPageNumber(parseInt(e.currentTarget.value, 10) || 1)}
                class="w-12 rounded border border-zinc-200 bg-zinc-50 px-1.5 py-0.5 text-center text-xs dark:border-zinc-700 dark:bg-zinc-800"
              />
              <span class="text-zinc-400">/ {rightDoc?.pageCount ?? 0}</span>
              <button
                type="button"
                disabled={!rightDoc || rightPage >= rightDoc.pageCount}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => setRightPageNumber(rightPage + 1)}
                title={$t("Sonraki Sayfa")}
              >
                <ChevronRight size={14} />
              </button>
            </div>

            {#if currentAlignment && currentAlignment.right_page === rightPage}
              <span class="rounded-full bg-zinc-100 px-2 py-0.5 text-[10px] font-medium text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300">
                {#if currentAlignment.status === "added"}
                  {$t("Yeni Eklenen Sayfa")}
                {:else if currentAlignment.status === "moved"}
                  {$t("Taşındı ← Sol #{page}", { page: currentAlignment.left_page ?? "" })}
                {:else if currentAlignment.left_page}
                  {$t("Eşleşen: Sol #{page} (%{percent})", {
                    page: currentAlignment.left_page,
                    percent: Math.round(currentAlignment.similarity * 100),
                  })}
                {/if}
              </span>
            {/if}

            <div class="flex items-center gap-0.5">
              <button
                type="button"
                disabled={!rightDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => changePaneZoom("right", -0.2)}
                title={$t("Uzaklaştır")}
              >
                <ZoomOut size={14} />
              </button>
              <span class="w-11 text-center font-mono text-[11px]">{$t("%{percent}", { percent: Math.round(rightScale * 100) })}</span>
              <button
                type="button"
                disabled={!rightDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => changePaneZoom("right", 0.2)}
                title={$t("Yakınlaştır")}
              >
                <ZoomIn size={14} />
              </button>
              <button
                type="button"
                disabled={!rightDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => fitPaneWidth("right")}
                title={$t("Genişliğe Sığdır")}
              >
                <MoveHorizontal size={13} />
              </button>
              <button
                type="button"
                disabled={!rightDoc}
                class="rounded p-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
                on:click={() => fitPanePage("right")}
                title={$t("Sayfaya Sığdır")}
              >
                <Maximize2 size={13} />
              </button>
            </div>
          </div>

          <!-- Sağ Tuval Kaydırma Alanı -->
          <div
            bind:this={rightScrollContainer}
            on:scroll={() => handlePaneScroll("right")}
            class="flex flex-1 items-start overflow-auto bg-zinc-100/80 p-3 dark:bg-zinc-950/60"
          >
            {#if rightDoc}
              <div class="relative mx-auto inline-block shadow-md">
                <canvas bind:this={rightCanvas} class="block bg-white"></canvas>
                <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
                <canvas
                  bind:this={rightHighlightCanvas}
                  on:click={(e) => handleCanvasClick("right", e)}
                  class="absolute inset-0 cursor-pointer"
                ></canvas>
              </div>
            {:else}
              <button
                type="button"
                on:click={() => pickFile("right")}
                class="flex h-full w-full cursor-pointer flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed border-zinc-300/80 bg-white/40 p-6 text-center text-xs text-zinc-400 transition-all hover:border-indigo-400 hover:bg-indigo-50/40 hover:text-indigo-600 dark:border-zinc-800 dark:bg-zinc-900/30 dark:hover:border-indigo-500/60 dark:hover:bg-indigo-950/20 dark:hover:text-indigo-300"
                title={$t("Karşılaştırılacak (Yeni) PDF dosyasını seçmek için tıklayın")}
              >
                <FileText size={32} class="opacity-50" />
                <p class="font-medium">{$t("Karşılaştırılacak (Yeni) PDF dosyasını seçin veya buraya sürükleyin")}</p>
              </button>
            {/if}
          </div>
        </div>
      </div>
    </div>

    <!-- SAĞ SONUÇ ÖZETİ, FİLTRE VE DEĞİŞİKLİK LİSTESİ PANELİ -->
    <CompareResultsSidebar
      {comparisonResult}
      {filteredSummary}
      {filteredChanges}
      {filterButtons}
      {activeFilter}
      bind:searchQuery
      {selectedChangeIndex}
      {getChangeColor}
      onExportReport={handleExportReport}
      onSelectFilter={(id) => {
        activeFilter = id;
        selectFirstResult();
      }}
      onSearchInput={selectFirstResult}
      onStepChange={stepChange}
      onSelectChange={selectChange}
    />
  </div>
</div>
