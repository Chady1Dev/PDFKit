<script lang="ts">
  /**
   * The PDF editor. This file owns the page level state and connects the parts:
   * logic lives in `lib/editor`, the visible pieces in `lib/components/editor`.
   */
  import { onDestroy, onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { Maximize } from "@lucide/svelte";
  import FileDropzone from "../components/FileDropzone.svelte";
  import SignaturePadModal from "../components/SignaturePadModal.svelte";
  import SignatureBadgeModal from "../components/SignatureBadgeModal.svelte";
  import ConfirmModal from "../components/ConfirmModal.svelte";
  import ContinuousPage from "../components/ContinuousPage.svelte";
  import PrintModal from "../components/PrintModal.svelte";
  import ExportConvertModal from "../components/ExportConvertModal.svelte";
  import PdfSearchBar from "../components/PdfSearchBar.svelte";
  import ActivePageOverlay from "../components/editor/ActivePageOverlay.svelte";
  import AutoScrollCompass from "../components/editor/AutoScrollCompass.svelte";
  import EditControls from "../components/editor/EditControls.svelte";
  import EditorReadingBar from "../components/editor/EditorReadingBar.svelte";
  import EditorSidebar from "../components/editor/EditorSidebar.svelte";
  import EditorTabBar from "../components/editor/EditorTabBar.svelte";
  import EditorTextSelectionBar from "../components/editor/EditorTextSelectionBar.svelte";
  import FormFieldLayer from "../components/editor/FormFieldLayer.svelte";
  import PageChangeBadge from "../components/editor/PageChangeBadge.svelte";
  import PageThumbnailList from "../components/editor/PageThumbnailList.svelte";
  import RemoveWatermarkModal from "../components/editor/RemoveWatermarkModal.svelte";
  import SaveMenu from "../components/editor/SaveMenu.svelte";
  import StyleControls from "../components/editor/StyleControls.svelte";
  import TextDraftInput from "../components/editor/TextDraftInput.svelte";
  import ToolPalette from "../components/editor/ToolPalette.svelte";
  import ZoomControls from "../components/editor/ZoomControls.svelte";
  import { verifyPdfSignatures, type SignatureVerificationResult } from "../api";
  import {
    activeDocId, closePdfDocument, openDocs, openPdfDocument, setFormValue, updateDocPage,
  } from "../docStore";
  import type { PdfDocHandle, PdfFormField, PdfLink } from "../pdf";
  import { pendingFiles, pendingOpenSearch, pendingPageJump } from "../stores";
  import { createAnnotationActions } from "../editor/annotationActions";
  import { createAutoScroll } from "../editor/autoScroll";
  import { computeCanvasCursor } from "../editor/cursor";
  import { createEditorContext } from "../editor/editorContext";
  import { handleEditorShortcut, type ShortcutActions } from "../editor/keyboardShortcuts";
  import { followLink } from "../editor/links";
  import { getPageFrame } from "../editor/pageDom";
  import { createPointerController } from "../editor/pointerController";
  import { neededConfirmations, saveDocument, type SaveConfirmation, type SaveHost } from "../editor/saveDocument";
  import { createTextDraft } from "../editor/textDraft";
  import { createTextMarkup } from "../editor/textMarkup";
  import { closedMenus, closeMenusOutside } from "../editor/toolbarMenus";
  import type { SearchHighlight } from "../editor/types";
  import { createViewport } from "../editor/viewport";
  import { removeDocumentWatermark, restoreWatermark } from "../editor/watermark";
  import { t } from "../i18n";

  // --- State -------------------------------------------------------------------------------

  let canvasContainer: HTMLDivElement | null = null;

  let busy = false;
  let isReadingMode = false;
  let showSidebar = true;
  let sidebarWidth = 104;
  let menus = { ...closedMenus };

  let showSearchBar = false;
  let searchBar: PdfSearchBar | null = null;
  let activeSearchMatch: SearchHighlight | null = null;
  let showSignatureModal = false;
  let showSignatureBadgeModal = false;
  let showExportConvertModal = false;
  let showPrintModal = false;
  let showRemoveWatermarkModal = false;
  let isRemovingWatermark = false;
  /** A save that waits until the user has agreed to everything in `confirmations`. */
  let pendingSave: { docId: string; saveAs: boolean; confirmations: SaveConfirmation[] } | null = null;
  let pendingCloseDocId: string | null = null;

  let signatureResult: SignatureVerificationResult | null = null;
  let signatureCheckedHandle: PdfDocHandle | null = null;
  let currentFormFields: PdfFormField[] = [];

  /** Raised to make sidebar thumbnails render again: all of them, or one page. */
  let docVersion = 0;
  let pageVersions: Record<number, number> = {};

  let showPageChangeBadge = false;
  let pageChangeDirection: "down" | "up" | null = null;
  let pageChangeBadgeTimer: ReturnType<typeof setTimeout> | null = null;

  $: activeDoc = $openDocs.find((d) => d.id === $activeDocId) || null;

  // --- Controllers -------------------------------------------------------------------------

  const getDoc = () => activeDoc;
  const getContainer = () => canvasContainer;
  const refreshAllThumbnails = () => { docVersion++; };

  const ctx = createEditorContext({
    getDoc,
    getSearchMatch: () => activeSearchMatch,
    onPageEdited: (page) => {
      pageVersions = { ...pageVersions, [page]: (pageVersions[page] || 0) + 1 };
    },
  });
  const { tools, selectedIds, history, surface } = ctx;
  const historyVersion = history.version;

  const viewport = createViewport({ getDoc, getContainer, isReadingMode: () => isReadingMode });
  const visiblePageRange = viewport.visibleRange;

  const autoScroll = createAutoScroll(getContainer);
  const autoScrollState = autoScroll.state;

  const textDraft = createTextDraft();
  const textDraftState = textDraft.draft;
  const textMarkup = createTextMarkup(ctx);
  const textSelection = textMarkup.selection;

  const actions = createAnnotationActions(ctx, {
    goToPageKeepingSelection: (page, direction) => setPage(page, { keepSelection: true, direction }),
    restoreWatermark: (entry, direction) => restoreWatermark(ctx, entry, direction, onDocumentReplaced),
  });

  const pointer = createPointerController(ctx, {
    getContainer,
    autoScroll,
    openTextInput: textDraft.open,
    commitTextInput,
    transferSelected: actions.transferSelected,
  });
  const pointerState = pointer.state;

  $: hasUndo = $historyVersion >= 0 && !!activeDoc && history.canUndo(activeDoc.id);
  $: hasRedo = $historyVersion >= 0 && !!activeDoc && history.canRedo(activeDoc.id);
  $: canvasCursor = computeCanvasCursor($autoScrollState, $tools, $pointerState);
  // With the select tool, the canvas lets clicks through to the text unless there is something to grab.
  $: overlayInteractive =
    $tools.tool !== "select" ||
    $pointerState.dragging ||
    $pointerState.resizing ||
    $pointerState.hoveringItem ||
    $pointerState.hoverHandle !== null ||
    $selectedIds.length > 0;

  onMount(() => {
    const unmountAutoScroll = autoScroll.mount();
    window.addEventListener("click", handleWindowClick);
    document.addEventListener("selectionchange", textMarkup.handleSelectionChange);
    return () => {
      unmountAutoScroll();
      window.removeEventListener("click", handleWindowClick);
      document.removeEventListener("selectionchange", textMarkup.handleSelectionChange);
    };
  });

  onDestroy(() => {
    commitTextInput();
    pointer.destroy();
    viewport.destroy();
    if (pageChangeBadgeTimer) clearTimeout(pageChangeBadgeTimer);
  });

  function handleWindowClick(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    if (target) menus = closeMenusOutside(target, menus);
  }

  // Another tool or tab ends the typing: what was written stays, an empty input goes away.
  let typingContext = "";
  $: {
    const context = `${$tools.tool} ${$activeDocId}`;
    if (context !== typingContext) {
      typingContext = context;
      commitTextInput();
    }
  }

  // These work with the document, so it has to be complete.
  $: if (showPrintModal || showExportConvertModal || showSignatureModal) commitTextInput();

  // --- Requests from other views -----------------------------------------------------------

  $: if ($pendingFiles && $pendingFiles.targetView === "editor") {
    const pdfs = $pendingFiles.paths.filter((p) => p.toLowerCase().endsWith(".pdf"));
    if (pdfs.length > 0) openPdfDocument(pdfs[0]);
    pendingFiles.set(null);
  }

  $: if ($pendingPageJump !== null && activeDoc) {
    const targetPage = $pendingPageJump;
    pendingPageJump.set(null);
    tick().then(() => setPage(targetPage));
  }

  $: if ($pendingOpenSearch && activeDoc) {
    pendingOpenSearch.set(false);
    tick().then(() => {
      showSearchBar = true;
    });
  }

  // --- Reactions to a new document or page -------------------------------------------------

  // Saving opens the document again, so its handle says more than its id.
  let shownHandle: PdfDocHandle | null = null;
  let shownPage = 0;

  $: if (activeDoc && (activeDoc.handle !== shownHandle || activeDoc.currentPage !== shownPage)) {
    shownHandle = activeDoc.handle;
    shownPage = activeDoc.currentPage;
    tick().then(() => surface.redraw());
    loadCurrentPageFormFields(activeDoc.handle, activeDoc.currentPage);
  }

  $: if (activeDoc) {
    // A saved file is opened again, and saving may have broken a signature.
    if (activeDoc.handle !== signatureCheckedHandle) {
      signatureCheckedHandle = activeDoc.handle;
      verifySignatures(activeDoc.path, activeDoc.unlockedPassword, activeDoc.handle);
    }
  } else {
    signatureResult = null;
    signatureCheckedHandle = null;
    showSignatureBadgeModal = false;
  }

  async function verifySignatures(path: string, password: string | undefined, handle: PdfDocHandle) {
    signatureResult = null;
    const result = await verifyPdfSignatures(path, password).catch(() => null);
    // The user may have switched documents in the meantime.
    if (handle === signatureCheckedHandle) signatureResult = result;
  }

  async function loadCurrentPageFormFields(handle: PdfDocHandle, page: number) {
    const fields = await handle.getPageFormFields(page, 1.0).catch(() => []);
    // Another page may have been opened in the meantime.
    if (handle === shownHandle && page === shownPage) currentFormFields = fields;
  }

  /** After the PDF itself was exchanged, e.g. by a watermark removal. */
  function onDocumentReplaced() {
    surface.redraw();
    refreshAllThumbnails();
  }

  // --- Documents and tabs ------------------------------------------------------------------

  async function openNewFileDialog() {
    const selected = await open({
      multiple: false,
      filters: [{ name: "PDF", extensions: ["pdf"] }],
    });
    if (typeof selected === "string") await openPdfDocument(selected);
  }

  function handleFileDrop(paths: string[]) {
    if (paths.length > 0) openPdfDocument(paths[0]);
  }

  function handleCloseTab(docId: string, e?: MouseEvent) {
    e?.stopPropagation();
    commitTextInput();
    if ($openDocs.find((d) => d.id === docId)?.hasUnsavedChanges) pendingCloseDocId = docId;
    else closePdfDocument(docId);
  }

  function confirmCloseTab() {
    if (!pendingCloseDocId) return;
    closePdfDocument(pendingCloseDocId);
    pendingCloseDocId = null;
  }

  // --- Pages -------------------------------------------------------------------------------

  /** Opens a page, scrolls to it and shows its number for a moment. */
  function setPage(page: number, options: { keepSelection?: boolean; direction?: "down" | "up" } = {}) {
    if (!activeDoc || page < 1 || page > activeDoc.pageCount) return;

    pageChangeDirection = options.direction || (page > activeDoc.currentPage ? "down" : "up");
    showPageChangeBadge = true;
    if (pageChangeBadgeTimer) clearTimeout(pageChangeBadgeTimer);
    pageChangeBadgeTimer = setTimeout(() => {
      showPageChangeBadge = false;
    }, 900);

    commitTextInput();
    updateDocPage(activeDoc.id, page);
    if (!options.keepSelection) $selectedIds = [];
    actions.resetPasteOffset();
    viewport.scrollToPage(page);
  }

  function stepPage(delta: 1 | -1): boolean {
    const target = (activeDoc?.currentPage ?? 0) + delta;
    if (!activeDoc || target < 1 || target > activeDoc.pageCount) return false;
    setPage(target);
    return true;
  }

  function handleLinkClick(link: PdfLink) {
    if (!activeDoc) return;
    followLink(link, activeDoc.pageCount, (page) => {
      setPage(page);
      getPageFrame(page)?.scrollIntoView({ behavior: "smooth" });
    });
  }

  async function toggleReadingMode() {
    const targetPage = activeDoc?.currentPage || 1;
    isReadingMode = !isReadingMode;
    try {
      await getCurrentWindow().setFullscreen(isReadingMode);
    } catch {}
    // The window needs a moment to reach its new size; the second call corrects a late one.
    setTimeout(() => viewport.scrollToPage(targetPage, false), 120);
    setTimeout(() => viewport.scrollToPage(targetPage, false), 300);
  }

  function handleContainerWheel(e: WheelEvent) {
    if (!activeDoc) return;
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      viewport.zoomBy(e.deltaY < 0 ? 0.15 : -0.15, e.clientX, e.clientY);
      return;
    }
    pointer.dragWheel(e);
  }

  // --- Editing -----------------------------------------------------------------------------

  /** Turns the open text input into an annotation. An empty one just disappears. */
  function commitTextInput() {
    const { visible, value, x, y, docId, page } = textDraft.current();
    if (!visible) return;
    textDraft.close();
    actions.addText(value, { x, y }, docId, page);
  }

  function openSearch() {
    commitTextInput();
    if (showSearchBar) searchBar?.focus();
    showSearchBar = true;
  }

  function closeSearch() {
    showSearchBar = false;
    activeSearchMatch = null;
    surface.redraw();
  }

  async function handleRemoveWatermark() {
    if (!activeDoc) return;
    isRemovingWatermark = true;
    if (await removeDocumentWatermark(ctx, onDocumentReplaced)) showRemoveWatermarkModal = false;
    isRemovingWatermark = false;
  }

  // --- Saving ------------------------------------------------------------------------------

  const saveHost: SaveHost = {
    forgetHistory: (docId) => history.forget(docId),
    setBusy: (value) => { busy = value; },
  };

  /** Saves, after asking when the file will lose its protection or parts of its content. */
  function requestSave(saveAs: boolean) {
    if (!activeDoc) return;
    commitTextInput();
    pendingSave = { docId: activeDoc.id, saveAs, confirmations: neededConfirmations(activeDoc.id) };
    saveWhenConfirmed();
  }

  function confirmSave() {
    if (!pendingSave) return;
    pendingSave = { ...pendingSave, confirmations: pendingSave.confirmations.slice(1) };
    saveWhenConfirmed();
  }

  function saveWhenConfirmed() {
    if (!pendingSave || pendingSave.confirmations.length > 0) return;
    const { docId, saveAs } = pendingSave;
    pendingSave = null;
    saveDocument(saveHost, docId, saveAs);
  }

  // --- Keyboard ----------------------------------------------------------------------------

  const shortcuts: ShortcutActions = {
    hasDocument: () => activeDoc !== null,
    hasSelection: () => $selectedIds.length > 0,
    hasClipboard: actions.hasClipboard,
    isTypingOnPage: () => textDraft.current().visible,
    isReadingMode: () => isReadingMode,
    isSearchOpen: () => showSearchBar,
    cancelTyping: textDraft.close,
    openSearch,
    closeSearch,
    save: requestSave,
    print: () => {
      commitTextInput();
      showPrintModal = true;
    },
    openFile: openNewFileDialog,
    closeTab: () => { if (activeDoc) handleCloseTab(activeDoc.id); },
    copy: actions.copySelected,
    paste: actions.paste,
    undo: actions.undo,
    redo: actions.redo,
    deleteSelection: actions.deleteSelected,
    clearSelection: () => {
      $selectedIds = [];
      surface.redraw();
    },
    useSelectTool: () => { $tools.tool = "select"; },
    zoomBy: viewport.zoomBy,
    zoomTo: viewport.zoomTo,
    stepPage,
    goToFirstPage: () => setPage(1),
    goToLastPage: () => { if (activeDoc) setPage(activeDoc.pageCount); },
    toggleReadingMode,
  };
</script>

<svelte:window on:keydown|capture={(e) => handleEditorShortcut(e, shortcuts)} />

<div class="flex flex-1 flex-col h-full overflow-hidden">
  {#if !isReadingMode}
    <EditorTabBar onCloseTab={handleCloseTab} onOpenFile={openNewFileDialog} />
  {/if}

  {#if !activeDoc}
    <!-- No document open -->
    <div class="flex flex-1 flex-col items-center justify-center p-8">
      <div class="w-full max-w-md">
        <FileDropzone extensions={["pdf"]} label={$t("Düzenlemek istediğiniz PDF'i buraya sürükleyin veya seçin")} onFiles={handleFileDrop} />
      </div>
    </div>
  {:else}
    {#if !isReadingMode}
      <!-- Toolbar -->
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-200 bg-white px-3 py-1.5 shadow-sm dark:border-zinc-800 dark:bg-zinc-900 shrink-0">
        <ToolPalette
          doc={activeDoc}
          {tools}
          bind:menus
          bind:showSidebar
          selectedText={$textSelection.text}
          {signatureResult}
          onApplyTextAction={textMarkup.apply}
          onAddSignature={() => (showSignatureModal = true)}
          onRemoveWatermark={() => (showRemoveWatermarkModal = true)}
          onShowSignatures={() => (showSignatureBadgeModal = true)}
        />

        <div class="flex flex-wrap items-center gap-2">
          <StyleControls
            {tools}
            bind:open={menus.style}
            selectedIds={$selectedIds}
            annotations={activeDoc.annotations[activeDoc.currentPage] || []}
            onStyleChange={actions.updateSelectedStyle}
          />

          <EditControls
            canUndo={hasUndo}
            canRedo={hasRedo}
            selectedCount={$selectedIds.length}
            bind:showSearchBar
            onUndo={actions.undo}
            onRedo={actions.redo}
            onDelete={actions.deleteSelected}
            onClearPage={actions.clearPage}
            onPrint={() => (showPrintModal = true)}
          />

          <div class="h-4 w-px bg-zinc-200 dark:bg-zinc-800"></div>

          <ZoomControls
            scale={activeDoc.scale}
            bind:open={menus.zoom}
            onZoomBy={viewport.zoomBy}
            onZoomTo={viewport.zoomTo}
            onFitWidth={viewport.fitToWidth}
            onFitPage={viewport.fitToPage}
          />

          <button
            class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800 transition-all"
            title={$t("Okuma Modu / Tam Ekran (F11)")}
            on:click={toggleReadingMode}
          >
            <Maximize size={14} />
          </button>

          <div class="h-4 w-px bg-zinc-200 dark:bg-zinc-800"></div>

          <SaveMenu
            bind:open={menus.save}
            {busy}
            hasUnsavedChanges={activeDoc.hasUnsavedChanges}
            onSave={() => requestSave(false)}
            onSaveAs={() => requestSave(true)}
            onExport={() => (showExportConvertModal = true)}
            onPrint={() => (showPrintModal = true)}
          />
        </div>
      </div>
    {/if}

    <div class="flex flex-1 min-h-0 overflow-hidden">
      {#if showSidebar && !isReadingMode}
        <EditorSidebar bind:width={sidebarWidth} doc={activeDoc} onSelectPage={(page) => setPage(page)}>
          <PageThumbnailList
            doc={activeDoc}
            {docVersion}
            {pageVersions}
            isDragging={$pointerState.dragging}
            dropPage={$pointerState.dropPage}
            onSelectPage={(p) => setPage(p)}
            onDropTarget={pointer.setDropPage}
            onDrop={actions.transferSelected}
          />
        </EditorSidebar>
      {/if}

      <!-- Pages -->
      <!-- svelte-ignore a11y-no-static-element-interactions -->
      <div
        bind:this={canvasContainer}
        on:wheel={handleContainerWheel}
        on:scroll={viewport.handleScroll}
        on:auxclick={(e) => { if (e.button === 1) e.preventDefault(); }}
        style={$autoScrollState.active ? `cursor: ${canvasCursor} !important; user-select: none;` : ""}
        class="relative flex-1 overflow-auto bg-zinc-200/60 p-6 dark:bg-zinc-950"
      >
        {#if showSearchBar}
          <PdfSearchBar
            bind:this={searchBar}
            doc={activeDoc}
            onJumpToPage={(p) => setPage(p)}
            onHighlightMatch={(match) => {
              activeSearchMatch = match;
              surface.redraw();
            }}
            onClose={closeSearch}
          />
        {/if}

        {#if showPageChangeBadge}
          <PageChangeBadge page={activeDoc.currentPage} pageCount={activeDoc.pageCount} direction={pageChangeDirection} />
        {/if}

        <div class="flex flex-col items-center py-4 min-w-fit w-full">
          {#each Array.from({ length: activeDoc.pageCount }, (_, i) => i + 1) as p (`${activeDoc.id}-p${p}`)}
            <ContinuousPage
              page={p}
              handle={activeDoc.handle}
              scale={activeDoc.scale}
              isVisible={p >= $visiblePageRange.start && p <= $visiblePageRange.end}
              isCurrentPage={p === activeDoc.currentPage}
              annotations={activeDoc.annotations[p] || []}
              onSelectPage={(selected) => setPage(selected)}
              onMouseDownPage={pointer.pageMouseDown}
              onMouseMovePage={pointer.pageMouseMove}
              onLinkClick={handleLinkClick}
              let:pagePixelWidth
              let:pagePixelHeight
              let:pageDims
            >
              {#if p === activeDoc.currentPage}
                {#if currentFormFields.length > 0}
                  <FormFieldLayer
                    fields={currentFormFields}
                    scale={activeDoc.scale}
                    values={activeDoc.formValues ?? {}}
                    onChange={(name, value) => { if (activeDoc) setFormValue(activeDoc.id, name, value); }}
                    onPrint={() => (showPrintModal = true)}
                  />
                {/if}

                <ActivePageOverlay
                  doc={activeDoc}
                  width={pagePixelWidth}
                  height={pagePixelHeight}
                  pageSize={pageDims}
                  {tools}
                  selectedIds={$selectedIds}
                  searchMatch={activeSearchMatch}
                  {surface}
                  {pointer}
                  cursor={canvasCursor}
                  interactive={overlayInteractive}
                />
              {/if}
              {#if $textDraftState.visible && $textDraftState.docId === activeDoc.id && $textDraftState.page === p}
                <TextDraftInput
                  {textDraft}
                  {tools}
                  scale={activeDoc.scale}
                  width={pagePixelWidth}
                  height={pagePixelHeight}
                  pageSize={pageDims}
                  onCommit={commitTextInput}
                />
              {/if}
            </ContinuousPage>
          {/each}
        </div>
      </div>

      <EditorTextSelectionBar
        selectedText={$textSelection.text}
        selectedTextRect={$textSelection.rect}
        onApplyTextAction={textMarkup.apply}
        onCopySelectedText={textMarkup.copy}
      />
    </div>

    <EditorReadingBar
      {activeDoc}
      {isReadingMode}
      onSetPage={(p) => setPage(p)}
      onChangeZoom={viewport.zoomBy}
      onToggleReadingMode={toggleReadingMode}
    />
  {/if}
</div>

{#if showSignatureModal}
  <SignaturePadModal
    onClose={() => (showSignatureModal = false)}
    onSaveSignature={actions.addSignature}
  />
{/if}

{#if showSignatureBadgeModal && signatureResult && activeDoc}
  <SignatureBadgeModal
    docName={activeDoc.name}
    result={signatureResult}
    onClose={() => (showSignatureBadgeModal = false)}
  />
{/if}

{#if showExportConvertModal && activeDoc}
  <ExportConvertModal
    doc={activeDoc}
    onClose={() => (showExportConvertModal = false)}
  />
{/if}

{#if showPrintModal && activeDoc}
  <PrintModal
    doc={activeDoc}
    onClose={() => (showPrintModal = false)}
  />
{/if}

{#if pendingSave?.confirmations[0] === "unprotected"}
  <ConfirmModal
    title={$t("Dosya Korumasız Kaydedilecek")}
    message={$t("Bu PDF parola veya izin kısıtlamasıyla korunuyor. Düzenlediğiniz dosya bu koruma olmadan kaydedilir; eline geçen herkes açıp değiştirebilir. Kaydettikten sonra \"Şifrele\" aracıyla yeniden parola koyabilirsiniz.")}
    confirmLabel={$t("Korumasız Kaydet")}
    cancelLabel={$t("Vazgeç")}
    onConfirm={confirmSave}
    onCancel={() => (pendingSave = null)}
  />
{:else if pendingSave?.confirmations[0] === "redaction"}
  <ConfirmModal
    title={$t("Kalıcı Sansür Onayı")}
    message={$t("Bu PDF'te Sansür uygulanan yerler tekrar düzenlenemez - Sansür kaldırılamaz. Kabul ediyor musunuz?")}
    confirmLabel={$t("Kabul Ediyorum ve Kaydet")}
    cancelLabel={$t("Vazgeç")}
    onConfirm={confirmSave}
    onCancel={() => (pendingSave = null)}
  />
{/if}

{#if pendingCloseDocId}
  <ConfirmModal
    title={$t("Belgeyi Kapatmak İstiyor musunuz?")}
    message={$t("Bu belgede kaydedilmemiş düzenlemeleriniz var. Kaydetmeden kapatırsanız değişiklikler kaybolacaktır.")}
    confirmLabel={$t("Kaydetmeden Kapat")}
    cancelLabel={$t("Vazgeç")}
    onConfirm={confirmCloseTab}
    onCancel={() => (pendingCloseDocId = null)}
  />
{/if}

{#if showRemoveWatermarkModal && activeDoc}
  <RemoveWatermarkModal
    {isRemovingWatermark}
    onConfirm={handleRemoveWatermark}
    onCancel={() => (showRemoveWatermarkModal = false)}
  />
{/if}

{#if $autoScrollState.active}
  <AutoScrollCompass
    {canvasCursor}
    anchorX={$autoScrollState.anchorX}
    anchorY={$autoScrollState.anchorY}
    dirUp={$autoScrollState.dirUp}
    dirDown={$autoScrollState.dirDown}
    dirLeft={$autoScrollState.dirLeft}
    dirRight={$autoScrollState.dirRight}
    onMouseDown={autoScroll.stop}
    onMouseUp={autoScroll.handleMouseUp}
  />
{/if}
