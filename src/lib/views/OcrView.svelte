<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import FileDropzone from "../components/FileDropzone.svelte";
  import ToolHeader from "../components/ToolHeader.svelte";
  import ActionButton from "../components/ActionButton.svelte";
  import ProgressBar from "../components/ProgressBar.svelte";
  import { openPdf, type PdfDocHandle } from "../pdf";
  import { baseName, isPasswordError } from "../api";
  import {
    canvasToGray,
    ocrClose,
    ocrLanguages,
    ocrRecognizePage,
    ocrSavePdf,
    ocrSaveText,
    ocrScale,
    ocrStart,
    parsePageRange,
    type OcrLanguage,
    type OcrPageText,
    type OcrSessionInfo,
  } from "../ocr";
  import { pushToast, pendingFiles } from "../stores";
  import { logActivity } from "../activityStore";
  import { errorText, locale, localeTag, msg, t, tr } from "../i18n";
  import {
    AlertTriangle,
    CheckCircle2,
    ClipboardCopy,
    FileDown,
    FileText,
    Loader2,
    RefreshCw,
    ScanText,
    X,
  } from "@lucide/svelte";

  let languages: OcrLanguage[] | null = null;
  let language = "";

  let input: string | null = null;
  let doc: PdfDocHandle | null = null;
  let session: OcrSessionInfo | null = null;
  /** Bumped whenever the document changes, so late async work can tell. */
  let generation = 0;

  let pageMode: "all" | "range" = "all";
  let rangeText = "";
  let force = false;

  let stage: "setup" | "running" | "done" = "setup";
  let cancelling = false;
  let saving = false;
  let queue: number[] = [];
  let finished = 0;
  let startedAt = 0;
  let results: OcrPageText[] = [];
  let failedPages: number[] = [];

  $: if ($pendingFiles && $pendingFiles.targetView === "ocr") {
    const pdfs = $pendingFiles.paths.filter((p) => p.toLowerCase().endsWith(".pdf"));
    if (pdfs.length > 0) load(pdfs);
    pendingFiles.set(null);
  }

  $: hasTurkish = languages?.some((l) => /^tr(-|$)/i.test(l.tag)) ?? false;
  $: chosenPages = !session
    ? []
    : pageMode === "all"
      ? session.pages.map((p) => p.page)
      : (parsePageRange(rangeText, session.pages.length) ?? []);
  $: rangeInvalid =
    pageMode === "range" &&
    rangeText.trim() !== "" &&
    session !== null &&
    parsePageRange(rangeText, session.pages.length) === null;
  $: withText = new Set(session?.pages.filter((p) => p.text !== "none").map((p) => p.page) ?? []);
  $: skipped = force ? 0 : chosenPages.filter((p) => withText.has(p)).length;
  $: toRecognize = force ? chosenPages : chosenPages.filter((p) => !withText.has(p));

  $: wordCount = results.reduce((sum, r) => sum + r.word_count, 0);
  $: fullText = results
    .map((r) => r.text)
    .filter(Boolean)
    .join("\n\n");
  $: remaining = (() => {
    if (stage !== "running" || finished === 0) return "";
    const seconds = ((Date.now() - startedAt) / finished / 1000) * (queue.length - finished);
    return seconds < 60
      ? $t("yaklaşık {n} sn kaldı", { n: Math.max(1, Math.round(seconds)) })
      : $t("yaklaşık {n} dk kaldı", { n: Math.round(seconds / 60) });
  })();
  $: progress = { current: Math.min(finished + 1, queue.length), total: queue.length, remaining };
  $: summary = [
    $t("{n} sayfa tarandı", { n: results.length }),
    finished < queue.length && $t("{n} sayfa taranmadan iptal edildi", { n: queue.length - finished }),
    failedPages.length > 0 && $t("okunamayan sayfalar: {pages}", { pages: failedPages.join(", ") }),
  ]
    .filter(Boolean)
    .join(", ");

  onMount(refreshLanguages);
  onDestroy(unload);

  async function refreshLanguages() {
    try {
      const found = await ocrLanguages();
      languages = found;
      if (!found.some((l) => l.tag === language)) {
        const turkish = found.find((l) => /^tr(-|$)/i.test(l.tag));
        language = (turkish ?? found[0])?.tag ?? "";
      }
    } catch (e) {
      languages = [];
      pushToast(tr("Hata: {error}", { error: errorText(e) }), "error");
    }
  }

  async function load(paths: string[]) {
    const path = paths[0];
    // The dropzone and the app-wide drop handler both report the same drop.
    if (!path || (path === input && !session)) return;
    if (stage === "running") {
      pushToast(tr("Önce devam eden metin tanımayı iptal edin."), "info");
      return;
    }
    unload();
    const mine = generation;
    input = path;
    let info: OcrSessionInfo | null = null;
    try {
      info = await ocrStart(path);
      const opened = mine === generation ? await openPdf(path) : null;
      if (mine !== generation) {
        ocrClose(info.id);
        opened?.destroy();
        return;
      }
      doc = opened;
      session = info;
    } catch (e) {
      if (info) ocrClose(info.id);
      if (mine !== generation) return;
      input = null;
      pushToast(
        isPasswordError(e)
          ? tr("Bu PDF parola korumalıdır. Önce 'Şifrele' aracından şifresini kaldırın.")
          : tr("Açılamadı: {error}", { error: errorText(e) }),
        "error"
      );
    }
  }

  function unload() {
    generation++;
    doc?.destroy();
    if (session) ocrClose(session.id);
    doc = null;
    session = null;
    input = null;
    pageMode = "all";
    rangeText = "";
    force = false;
    resetResults();
  }

  function resetResults() {
    stage = "setup";
    cancelling = false;
    results = [];
    failedPages = [];
    finished = 0;
    queue = [];
  }

  async function run() {
    if (!doc || !session || !language || toRecognize.length === 0) return;
    const mine = generation;
    const [activeDoc, sessionId, activeLanguage, activeForce] = [doc, session.id, language, force];
    resetResults();
    queue = toRecognize;
    stage = "running";
    startedAt = Date.now();
    let lastError: unknown = null;

    // One page at a time: neither side ever holds more than a single image.
    for (const page of queue) {
      if (cancelling) break;
      try {
        const size = await activeDoc.getPageDimensions(page);
        const canvas = await activeDoc.renderPage(page, ocrScale(size.width, size.height));
        const image = canvasToGray(canvas);
        canvas.width = canvas.height = 0; // releases the bitmap right away
        const result = await ocrRecognizePage(sessionId, page, activeLanguage, activeForce, image);
        if (mine !== generation) return;
        results = [...results, result];
      } catch (e) {
        if (mine !== generation) return;
        lastError = e;
        failedPages = [...failedPages, page];
      }
      finished++;
    }

    if (results.length === 0) {
      if (lastError) pushToast(tr("Hata: {error}", { error: tr(String(lastError)) }), "error");
      resetResults();
      return;
    }
    stage = "done";
    if (cancelling) {
      pushToast(tr("İptal edildi. {done} / {total} sayfa tarandı.", { done: finished, total: queue.length }), "info");
    }
  }

  function stem(): string {
    return baseName(input ?? tr("belge")).replace(/\.pdf$/i, "");
  }

  async function savePdf() {
    if (!session || !input) return;
    const output = await save({
      filters: [{ name: "PDF", extensions: ["pdf"] }],
      defaultPath: stem() + tr("_aranabilir.pdf"),
    });
    if (!output) return;
    saving = true;
    try {
      await ocrSavePdf(session.id, output);
      logActivity([baseName(input)], msg("Aranabilir PDF Oluşturuldu"), output);
      pushToast(tr("Aranabilir PDF kaydedildi: {name}", { name: baseName(output) }), "success", {
        label: tr("Klasöre Git"),
        path: output,
      });
    } catch (e) {
      pushToast(tr("Hata: {error}", { error: errorText(e) }), "error");
    } finally {
      saving = false;
    }
  }

  async function saveText() {
    if (!session || !input) return;
    const output = await save({
      filters: [{ name: tr("Metin"), extensions: ["txt"] }],
      defaultPath: `${stem()}.txt`,
    });
    if (!output) return;
    saving = true;
    try {
      await ocrSaveText(session.id, output);
      logActivity([baseName(input)], msg("Metin Tanındı (TXT)"), output);
      pushToast(tr("Metin kaydedildi: {name}", { name: baseName(output) }), "success", {
        label: tr("Klasöre Git"),
        path: output,
      });
    } catch (e) {
      pushToast(tr("Hata: {error}", { error: errorText(e) }), "error");
    } finally {
      saving = false;
    }
  }

  async function copyText() {
    try {
      await navigator.clipboard.writeText(fullText);
      pushToast(tr("Metin panoya kopyalandı."), "success");
    } catch (e) {
      pushToast(tr("Kopyalanamadı: {error}", { error: errorText(e) }), "error");
    }
  }
</script>

<ToolHeader
  title={$t("Metin Tanıma (OCR)")}
  description={$t("Taranmış PDF'leri aranabilir yapar, içindeki metni çıkarır")}
>
  {#if session && stage === "setup"}
    <ActionButton variant="ghost" label={$t("Dosyayı Değiştir")} onClick={unload}>
      <RefreshCw size={15} />
    </ActionButton>
    <ActionButton label={$t("Metni Tanı")} disabled={!language || toRecognize.length === 0} onClick={run}>
      <ScanText size={16} />
    </ActionButton>
  {:else if stage === "running"}
    <ActionButton
      variant="ghost"
      label={cancelling ? $t("İptal ediliyor…") : $t("İptal")}
      disabled={cancelling}
      onClick={() => (cancelling = true)}
    >
      <X size={15} />
    </ActionButton>
  {:else if stage === "done"}
    <ActionButton variant="ghost" label={$t("Yeni Dosya")} disabled={saving} onClick={unload}>
      <RefreshCw size={15} />
    </ActionButton>
    <ActionButton label={$t("Aranabilir PDF Kaydet")} busy={saving} disabled={saving || wordCount === 0} onClick={savePdf}>
      <FileDown size={16} />
    </ActionButton>
  {/if}
</ToolHeader>

{#if languages && !hasTurkish}
  <div class="mb-4 flex items-start gap-3 rounded-2xl border border-amber-300/70 bg-amber-50 p-4 text-amber-900 dark:border-amber-500/30 dark:bg-amber-950/30 dark:text-amber-200">
    <AlertTriangle size={18} class="mt-0.5 shrink-0" />
    <div class="min-w-0 flex-1 text-xs leading-relaxed">
      <p class="text-sm font-bold">{$t("Türkçe metin tanıma bu bilgisayarda yüklü değil")}</p>
      <p class="mt-1">
        {#if languages.length > 0}
          {$t("Yüklü dillerle devam edebilirsiniz, ancak ğ, ı, ş, İ gibi harfler yanlış okunabilir.")}
        {/if}
        {$t("Eklemek için Windows'ta")} <strong>{$t("Ayarlar → Zaman ve dil → Dil ve bölge")}</strong>
        {$t("sayfasını açın. Türkçe listede yoksa")} <strong>{$t("Dil ekle")}</strong>
        {$t("ile ekleyin; ardından Türkçe'nin yanındaki")} <strong>{$t("⋯ → Dil seçenekleri")}</strong>
        {$t("bölümünden")} <strong>{$t("Optik karakter tanıma")}</strong> {$t("özelliğini indirin.")}
      </p>
    </div>
    <button
      type="button"
      class="flex shrink-0 items-center gap-1.5 rounded-lg border border-amber-400/60 px-3 py-1.5 text-xs font-semibold transition-colors hover:bg-amber-100 dark:border-amber-500/40 dark:hover:bg-amber-900/40"
      on:click={refreshLanguages}
    >
      <RefreshCw size={13} /> {$t("Yeniden Denetle")}
    </button>
  </div>
{/if}

{#if !input}
  <FileDropzone extensions={["pdf"]} label={$t("Metni tanınacak PDF belgesini sürükleyin veya seçin")} onFiles={load} />
{:else}
  <div class="rounded-2xl border border-zinc-200 bg-white p-5 shadow-sm dark:border-zinc-800 dark:bg-zinc-900">
    <div class="flex items-center gap-3.5 min-w-0">
      <div class="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600 dark:bg-indigo-950/60 dark:text-indigo-400">
        <FileText size={24} />
      </div>
      <div class="min-w-0">
        <p class="truncate text-sm font-semibold text-zinc-900 dark:text-zinc-100" title={input}>{baseName(input)}</p>
        <p class="mt-1 flex items-center gap-1.5 text-xs text-zinc-500 dark:text-zinc-400">
          {#if session}
            {$t("{n} sayfa", { n: session.pages.length })}
            {#if withText.size > 0}&bull; {$t("{n} sayfada zaten seçilebilir metin var", { n: withText.size })}{/if}
          {:else}
            <Loader2 size={13} class="animate-spin" /> {$t("Belge inceleniyor…")}
          {/if}
        </p>
      </div>
    </div>
  </div>

  {#if session && stage === "setup"}
    <div class="mt-4 rounded-2xl border border-zinc-200 bg-white p-5 shadow-sm dark:border-zinc-800 dark:bg-zinc-900">
      <div class="grid grid-cols-1 gap-5 sm:grid-cols-2">
        <div>
          <label for="ocr-language" class="block text-sm font-bold text-zinc-900 dark:text-zinc-100">{$t("Belgenin dili")}</label>
          <p class="mb-2 text-xs text-zinc-500 dark:text-zinc-400">{$t("Windows'ta yüklü metin tanıma dilleri")}</p>
          <select
            id="ocr-language"
            bind:value={language}
            disabled={!languages || languages.length === 0}
            class="w-full rounded-lg border border-zinc-300 bg-white px-3 py-2 text-sm text-zinc-900 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-100"
          >
            {#each languages ?? [] as item (item.tag)}
              <option value={item.tag}>{item.name}</option>
            {:else}
              <option value="">{$t("Yüklü dil yok")}</option>
            {/each}
          </select>
        </div>

        <fieldset>
          <legend class="text-sm font-bold text-zinc-900 dark:text-zinc-100">{$t("Sayfalar")}</legend>
          <p class="mb-2 text-xs text-zinc-500 dark:text-zinc-400">{$t("Tüm belge veya belirli bir aralık")}</p>
          <div class="flex flex-wrap items-center gap-x-4 gap-y-2 text-sm text-zinc-700 dark:text-zinc-200">
            <label class="flex items-center gap-2">
              <input type="radio" bind:group={pageMode} value="all" class="accent-indigo-600" /> {$t("Tümü")}
            </label>
            <label class="flex items-center gap-2">
              <input type="radio" bind:group={pageMode} value="range" class="accent-indigo-600" /> {$t("Aralık")}
            </label>
            <input
              type="text"
              bind:value={rangeText}
              on:focus={() => (pageMode = "range")}
              placeholder={$t("örn. 1-3, 5-8")}
              aria-label={$t("Sayfa aralığı")}
              aria-invalid={rangeInvalid}
              class="w-36 rounded-lg border bg-white px-2.5 py-1.5 text-sm text-zinc-900 dark:bg-zinc-800 dark:text-zinc-100
                {rangeInvalid ? 'border-red-500' : 'border-zinc-300 dark:border-zinc-700'}"
            />
          </div>
          {#if rangeInvalid}
            <p class="mt-1.5 text-xs text-red-600 dark:text-red-400">
              {$t("Geçersiz aralık. 1 ile {max} arasında sayfa yazın.", { max: session.pages.length })}
            </p>
          {/if}
        </fieldset>
      </div>

      {#if withText.size > 0}
        <label class="mt-5 flex items-start gap-2.5 border-t border-zinc-200 pt-4 text-sm text-zinc-700 dark:border-zinc-800 dark:text-zinc-200">
          <input type="checkbox" bind:checked={force} class="mt-0.5 accent-indigo-600" />
          <span>
            {$t("Metni olan sayfaları da tara")}
            <span class="mt-0.5 block text-xs text-zinc-500 dark:text-zinc-400">
              {$t("Yalnızca mevcut metin bozuksa kullanın. Sayfanın kendi metni silinmez, bu yüzden aramada aynı kelime iki kez çıkabilir. PDFkit'in daha önce eklediği metin katmanı ise yenilenir.")}
            </span>
          </span>
        </label>
      {/if}

      <p class="mt-4 text-xs font-medium text-zinc-600 dark:text-zinc-300">
        {#if toRecognize.length > 0 && skipped > 0}
          {$t("{n} sayfa taranacak, metni olan {skipped} sayfa atlanacak.", { n: toRecognize.length, skipped })}
        {:else if toRecognize.length > 0}
          {$t("{n} sayfa taranacak.", { n: toRecognize.length })}
        {:else if skipped > 0}
          {$t("Seçilen sayfaların tamamında zaten seçilebilir metin var, taramaya gerek yok.")}
        {:else}
          {$t("Taranacak sayfaları seçin.")}
        {/if}
      </p>
    </div>
  {:else if stage === "running"}
    <div class="mt-4 rounded-2xl border border-zinc-200 bg-white p-5 shadow-sm dark:border-zinc-800 dark:bg-zinc-900" aria-live="polite">
      <ProgressBar
        percent={(finished / queue.length) * 100}
        label={remaining
          ? $t("{current} / {total} sayfa taranıyor, {remaining}", progress)
          : $t("{current} / {total} sayfa taranıyor", progress)}
      />
      <p class="mt-3 text-xs text-zinc-500 dark:text-zinc-400">{$t("Sayfalar bu bilgisayarda taranır, hiçbir yere gönderilmez.")}</p>
    </div>
  {:else if stage === "done"}
    <div class="mt-4 rounded-2xl border border-zinc-200 bg-white p-5 shadow-sm dark:border-zinc-800 dark:bg-zinc-900">
      <div class="mb-4 flex flex-wrap items-center justify-between gap-3">
        <div class="flex items-center gap-3">
          <div
            class="flex h-10 w-10 items-center justify-center rounded-xl text-white
              {wordCount > 0 ? 'bg-emerald-500' : 'bg-amber-500'}"
          >
            {#if wordCount > 0}<CheckCircle2 size={22} />{:else}<AlertTriangle size={22} />{/if}
          </div>
          <div>
            <h3 class="text-base font-bold text-zinc-900 dark:text-zinc-100">
              {wordCount > 0 ? $t("{n} kelime tanındı", { n: wordCount.toLocaleString(localeTag($locale)) }) : $t("Metin bulunamadı")}
            </h3>
            <p class="text-xs text-zinc-500 dark:text-zinc-400">
              {summary}.
            </p>
          </div>
        </div>
        <div class="flex items-center gap-2">
          <ActionButton variant="ghost" label={$t("Metni Kopyala")} disabled={wordCount === 0} onClick={copyText}>
            <ClipboardCopy size={15} />
          </ActionButton>
          <ActionButton variant="ghost" label={$t("TXT Olarak Kaydet")} disabled={saving || wordCount === 0} onClick={saveText}>
            <FileText size={15} />
          </ActionButton>
        </div>
      </div>

      {#if wordCount > 0}
        <div class="max-h-[45vh] select-text overflow-y-auto rounded-xl border border-zinc-200 bg-zinc-50 p-4 dark:border-zinc-800 dark:bg-zinc-950/50">
          {#each results as result (result.page)}
            <p class="mb-1 text-[11px] font-semibold text-zinc-500 dark:text-zinc-400">{$t("Sayfa {page}", { page: result.page })}</p>
            <p class="mb-4 whitespace-pre-wrap break-words text-sm leading-relaxed text-zinc-800 last:mb-0 dark:text-zinc-200">{result.text || $t("(metin bulunamadı)")}</p>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
{/if}
