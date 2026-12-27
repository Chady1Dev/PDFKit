<script lang="ts">
  import { onDestroy } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import FileDropzone from "../components/FileDropzone.svelte";
  import ToolHeader from "../components/ToolHeader.svelte";
  import ActionButton from "../components/ActionButton.svelte";
  import ThumbnailGrid, { type GridItem } from "../components/ThumbnailGrid.svelte";
  import PreviewModal from "../components/PreviewModal.svelte";
  import { openPdf, type PdfDocHandle } from "../pdf";
  import { splitPdf, organizePdf, baseName, type PageRange } from "../api";
  import { pushToast, pendingFiles } from "../stores";
  import { logActivity } from "../activityStore";
  import { errorText, msg, t, tr } from "../i18n";
  import { CheckSquare, Square, FolderDown, FileDown } from "@lucide/svelte";

  let doc: PdfDocHandle | null = null;
  let items: GridItem[] = [];
  let selection = new Set<number>();
  let previewIndex: number | null = null;
  let rangesText = "";
  let busy = false;

  $: if ($pendingFiles && $pendingFiles.targetView === "split") {
    const pdfs = $pendingFiles.paths.filter((p) => p.toLowerCase().endsWith(".pdf"));
    if (pdfs.length > 0) {
      load(pdfs);
    }
    pendingFiles.set(null);
  }

  async function load(paths: string[]) {
    await unload();
    try {
      doc = await openPdf(paths[0]);
      items = Array.from({ length: doc.pageCount }, (_, i) => ({
        key: `p${i + 1}`,
        page: i + 1,
        rotation: 0,
      }));
    } catch (e) {
      pushToast(tr("Açılamadı: {error}", { error: errorText(e) }), "error");
    }
  }

  async function unload() {
    if (doc) await doc.destroy();
    doc = null;
    items = [];
    selection = new Set();
    previewIndex = null;
    rangesText = "";
  }

  onDestroy(unload);

  function toggleSelection(index: number) {
    const next = new Set(selection);
    if (next.has(index)) next.delete(index);
    else next.add(index);
    selection = next;
  }

  function selectAll() {
    selection = new Set(items.map((_, i) => i));
  }

  function clearSelection() {
    selection = new Set();
  }

  /** Reads "1-3, 5, 8-" (8 to the end). Null if any part of it is no page range of the document. */
  function parseRanges(text: string, pageCount: number): PageRange[] | null {
    const ranges: PageRange[] = [];
    for (const part of text.split(/[,;]/).map((p) => p.trim()).filter(Boolean)) {
      const match = part.match(/^(\d+)(?:\s*([-–])\s*(\d*))?$/);
      if (!match) return null;
      const start = Number(match[1]);
      const end = !match[2] ? start : match[3] ? Number(match[3]) : pageCount;
      if (start < 1 || end < start || end > pageCount) return null;
      // The same range twice would be the same file twice.
      if (!ranges.some((r) => r.start === start && r.end === end)) ranges.push({ start, end });
    }
    return ranges.length > 0 ? ranges : null;
  }

  $: customRanges = rangesText.trim() && doc ? parseRanges(rangesText, doc.pageCount) : null;
  $: rangesInvalid = rangesText.trim() !== "" && customRanges === null;
  // An empty list makes one file of every page.
  $: effectiveRanges =
    customRanges ?? [...selection].sort((a, b) => a - b).map((i) => ({ start: i + 1, end: i + 1 }));

  // 1. Extract selected pages into a single PDF
  async function extractSelectedToSinglePdf() {
    if (!doc || selection.size === 0) {
      pushToast(tr("Lütfen çıkarılacak sayfaları seçin."), "info");
      return;
    }
    const sortedPages = [...selection].sort((a, b) => a - b).map((i) => i + 1);
    const stem = baseName(doc.path).replace(/\.pdf$/i, "");
    const output = await save({
      filters: [{ name: "PDF", extensions: ["pdf"] }],
      defaultPath: tr("{stem}_secilen_sayfalar.pdf", { stem }),
    });
    if (!output) return;

    busy = true;
    try {
      const organizePayload = sortedPages.map((p) => ({ source_page: p, rotate_delta: 0 }));
      const result = await organizePdf(doc.path, organizePayload, output);
      logActivity([baseName(doc.path)], msg("Sayfalar Ayrıldı (Tek PDF)"), output);
      pushToast(tr("{n} sayfa içeren PDF başarıyla kaydedildi: {name}", { n: result.total_pages, name: baseName(output) }), "success", {
        label: tr("Klasöre Git"),
        path: output,
      });
    } catch (e) {
      pushToast(tr("Hata: {error}", { error: errorText(e) }), "error");
    } finally {
      busy = false;
    }
  }

  // 2. Split into separate files in a selected directory
  async function runSplitToFolder() {
    if (!doc) return;
    const selected = await open({ directory: true, multiple: false });
    const outputDir = Array.isArray(selected) ? selected[0] : selected;
    if (!outputDir) return;

    busy = true;
    try {
      const result = await splitPdf(doc.path, effectiveRanges, outputDir);
      logActivity([baseName(doc.path)], msg("Sayfalar Ayrıldı (Klasöre)"), outputDir);
      pushToast(tr("{n} adet PDF dosyası oluşturuldu: {name}", { n: result.outputs.length, name: baseName(outputDir) }), "success", {
        label: tr("Klasöre Git"),
        path: outputDir,
      });
    } catch (e) {
      pushToast(tr("Hata: {error}", { error: errorText(e) }), "error");
    } finally {
      busy = false;
    }
  }
</script>

<ToolHeader
  title={$t("PDF Ayır")}
  description={$t("İstediğiniz sayfaları TİK atarak seçip tek bir PDF yapabilir veya sayfaları ayrı ayrı dosyalara bölebilirsiniz.")}
>
  {#if doc}
    <div class="flex items-center gap-2">
      {#if selection.size > 0}
        <ActionButton
          label={$t("Seçilenleri Tek PDF Yap ({n})", { n: selection.size })}
          {busy}
          disabled={busy}
          onClick={extractSelectedToSinglePdf}
        >
          <FileDown size={15} />
        </ActionButton>
      {/if}
      <ActionButton
        variant={selection.size > 0 ? "ghost" : "primary"}
        label={rangesText.trim()
          ? $t("Aralıklara Göre Böl ({n} dosya)", { n: effectiveRanges.length })
          : selection.size > 0
          ? $t("Seçilenleri Ayrı Dosya Yap ({n} dosya)", { n: selection.size })
          : $t("Her Sayfayı Ayrı Dosya Yap ({n} dosya)", { n: doc.pageCount })}
        {busy}
        disabled={busy || rangesInvalid}
        onClick={runSplitToFolder}
      >
        <FolderDown size={15} />
      </ActionButton>
    </div>
  {/if}
</ToolHeader>

{#if !doc}
  <FileDropzone extensions={["pdf"]} label={$t("Ayırılacak PDF'i sürükleyin veya seçin")} onFiles={load} />
{:else}
  <div class="mb-3 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-zinc-200 bg-white p-2.5 shadow-sm dark:border-zinc-800 dark:bg-zinc-900">
    <div class="flex items-center gap-2">
      <button
        type="button"
        class="inline-flex items-center gap-1.5 rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 py-1 text-xs font-semibold text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200 dark:hover:bg-zinc-700"
        on:click={selectAll}
      >
        <CheckSquare size={13} /> {$t("Tümünü Seç")}
      </button>

      <button
        type="button"
        disabled={selection.size === 0}
        class="inline-flex items-center gap-1.5 rounded-lg border border-zinc-200 bg-zinc-50 px-2.5 py-1 text-xs font-semibold text-zinc-700 hover:bg-zinc-100 disabled:opacity-40 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200 dark:hover:bg-zinc-700"
        on:click={clearSelection}
      >
        <Square size={13} /> {$t("Seçimi Kaldır")}
      </button>

      <div class="h-4 w-px bg-zinc-200 dark:bg-zinc-800 mx-1"></div>

      {#if selection.size > 0}
        <span class="rounded-full bg-indigo-100 px-2.5 py-0.5 text-xs font-semibold text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300">
          {$t("{selected} / {n} sayfa seçildi", { selected: selection.size, n: doc.pageCount })}
        </span>
      {:else}
        <span class="text-xs text-zinc-500 dark:text-zinc-400">
          {$t("Sayfa seçimi yapılmadı (Tüm sayfalar)")}
        </span>
      {/if}
    </div>

    <div class="flex items-center gap-2">
      <span class="text-xs text-zinc-400">{$t("Özel Aralık:")}</span>
      <input
        class="w-44 rounded-lg border bg-white px-2.5 py-1 text-xs text-zinc-900 dark:bg-zinc-800 dark:text-zinc-100
          {rangesInvalid ? 'border-red-500' : 'border-zinc-300 dark:border-zinc-700'}"
        bind:value={rangesText}
        placeholder={$t("örn. 1-3, 5-8")}
        aria-invalid={rangesInvalid}
      />
      {#if rangesInvalid}
        <span class="text-xs text-red-600 dark:text-red-400">
          {$t("1 ile {n} arasında sayfa veya aralık yazın", { n: doc.pageCount })}
        </span>
      {/if}
      <span class="text-xs font-medium text-zinc-400 truncate max-w-[150px]" title={doc.path}>
        {baseName(doc.path)}
      </span>
    </div>
  </div>

  <ThumbnailGrid
    {items}
    {selection}
    showCheckbox={true}
    renderPage={doc.renderPage}
    onToggleSelect={toggleSelection}
    onSelect={(_, i) => toggleSelection(i)}
    onPreview={(i) => (previewIndex = i)}
  />
{/if}

{#if previewIndex !== null && doc}
  <PreviewModal
    {items}
    index={previewIndex}
    renderPage={doc.renderPage}
    onClose={() => (previewIndex = null)}
  />
{/if}
