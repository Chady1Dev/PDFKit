<script lang="ts">
  import { save } from "@tauri-apps/plugin-dialog";
  import {
    Lock,
    LockOpen,
    ChevronDown,
    FileText,
    ShieldCheck,
    ShieldAlert,
    Sparkles,
    AlertTriangle,
    CheckCircle2,
    FileSignature,
    KeyRound,
  } from "@lucide/svelte";
  import FileDropzone from "../components/FileDropzone.svelte";
  import ToolHeader from "../components/ToolHeader.svelte";
  import ActionButton from "../components/ActionButton.svelte";
  import SignatureBadgeModal from "../components/SignatureBadgeModal.svelte";
  import {
    encryptPdf,
    decryptPdf,
    inspectPdfMetadata,
    verifyPdfSignatures,
    sanitizePdf,
    baseName,
    type PdfMetadataReport,
    type SignatureVerificationResult,
  } from "../api";
  import { pushToast, pendingFiles } from "../stores";
  import { logActivity } from "../activityStore";
  import { unlockPdfWithPrompt } from "../passwordPromptStore";

  $: if ($pendingFiles && $pendingFiles.targetView === "security") {
    const pdfs = $pendingFiles.paths.filter((p) => p.toLowerCase().endsWith(".pdf"));
    if (pdfs.length > 0) {
      selectInputFile(pdfs[0]);
    }
    pendingFiles.set(null);
  }

  let mode: "encrypt" | "decrypt" | "sanitize" = "encrypt";
  let input: string | null = null;
  let userPassword = "";
  let ownerPassword = "";
  let algorithm = "aes256";
  let allowPrint = true;
  let allowCopy = true;
  let allowModify = false;
  let allowAnnotate = true;
  let busy = false;

  // Inspection & Sanitize state
  let inspecting = false;
  let inspectionEncrypted = false;
  let inspectPassword: string | null = null;
  let metadataReport: PdfMetadataReport | null = null;
  let signatureReport: SignatureVerificationResult | null = null;
  let showSignatureModal = false;
  let removeAnnotations = false;
  let flattenForms = false;

  const inputCls =
    "rounded-lg border border-zinc-300 bg-white px-3 py-2 text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100";

  async function selectInputFile(path: string, passwordOverride: string | null = null) {
    input = path;
    inspecting = true;
    inspectionEncrypted = false;
    inspectPassword = passwordOverride;
    metadataReport = null;
    signatureReport = null;

    try {
      const [metaRes, sigRes] = await Promise.all([
        inspectPdfMetadata(path, passwordOverride),
        verifyPdfSignatures(path, passwordOverride),
      ]);
      if (input === path) {
        metadataReport = metaRes;
        signatureReport = sigRes;
      }
    } catch (e) {
      const msg = String(e || "").toLowerCase();
      if (msg.includes("password") || msg.includes("encrypted")) {
        if (input === path) {
          inspectionEncrypted = true;
        }
      } else {
        console.warn("Security inspection warning:", e);
      }
    } finally {
      if (input === path) {
        inspecting = false;
      }
    }
  }

  async function unlockForInspection() {
    if (!input) return;
    const unlocked = await unlockPdfWithPrompt(input);
    if (unlocked) {
      await selectInputFile(input, unlocked.password);
    }
  }

  async function run(targetMode: "encrypt" | "decrypt" | "sanitize" = mode) {
    if (!input) {
      pushToast("Lütfen önce bir PDF dosyası seçin.", "warning");
      return;
    }

    const suffix =
      targetMode === "encrypt"
        ? "_sifreli.pdf"
        : targetMode === "decrypt"
        ? "_sifresiz.pdf"
        : "_temiz.pdf";

    const defaultName = baseName(input).replace(/\.pdf$/i, "") + suffix;
    const output = await save({
      filters: [{ name: "PDF", extensions: ["pdf"] }],
      defaultPath: defaultName,
    });
    if (!output) return;

    busy = true;
    try {
      let result;
      if (targetMode === "encrypt") {
        result = await encryptPdf(
          input,
          output,
          userPassword,
          ownerPassword,
          {
            allow_print: allowPrint,
            allow_copy: allowCopy,
            allow_modify: allowModify,
            allow_annotate: allowAnnotate,
          },
          algorithm,
        );
        logActivity([baseName(input)], "Şifrelendi", output);
      } else if (targetMode === "decrypt") {
        result = await decryptPdf(input, output, userPassword);
        logActivity([baseName(input)], "Şifre Kaldırıldı", output);
      } else {
        result = await sanitizePdf(
          input,
          output,
          inspectPassword,
          removeAnnotations,
          flattenForms,
        );
        logActivity([baseName(input)], "Metadata & Gizli İzler Temizlendi", output);
      }

      pushToast(`Kaydedildi: ${baseName(result.outputs[0])}`, "success", {
        label: "Klasöre Git",
        path: output,
      });
    } catch (e) {
      pushToast(`Hata: ${e}`, "error");
    } finally {
      busy = false;
    }
  }

  $: sigIntact =
    signatureReport?.signatures?.length &&
    signatureReport.signatures.every((s) => s.byte_range_valid && s.covers_whole_document);

  $: totalLeakItems = metadataReport
    ? metadataReport.info_fields.length +
      (metadataReport.has_xmp_metadata ? 1 : 0) +
      (metadataReport.has_javascript ? 1 : 0) +
      metadataReport.embedded_files_count
    : 0;
</script>

<ToolHeader
  title="Güvenlik, E-İmza & Gizli Veri Temizliği"
  description="AES-256 şifreleme, PAdES E-İmza doğrulama ve KVKK/kurumsal uyumlu metadata kazıma — %100 çevrimdışı"
/>

<FileDropzone
  extensions={["pdf"]}
  label="PDF dosyasını sürükleyin veya seçin"
  onFiles={(p) => selectInputFile(p[0])}
/>

{#if input}
  <div class="mt-3 mb-1 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-zinc-200 bg-white px-3.5 py-2.5 text-xs dark:border-zinc-800 dark:bg-zinc-900 max-w-6xl">
    <div class="flex flex-wrap items-center gap-2.5 min-w-0">
      <FileText size={15} class="text-indigo-600 dark:text-indigo-400 shrink-0" />
      <span class="font-medium text-zinc-700 dark:text-zinc-300 truncate">
        Seçili Belge: <span class="font-mono text-zinc-500 dark:text-zinc-400">{baseName(input)}</span>
      </span>

      {#if inspecting}
        <span class="rounded-full bg-zinc-100 px-2 py-0.5 text-[11px] text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400">
          Analiz ediliyor...
        </span>
      {:else if inspectionEncrypted}
        <button
          type="button"
          class="inline-flex items-center gap-1 rounded-full bg-amber-50 px-2.5 py-0.5 text-[11px] font-semibold text-amber-700 border border-amber-200 hover:bg-amber-100 dark:bg-amber-950/50 dark:text-amber-300 dark:border-amber-900/60"
          on:click={unlockForInspection}
        >
          <KeyRound size={12} /> Parola Korumalı (Analiz için Aç)
        </button>
      {:else if signatureReport?.has_signatures}
        <button
          type="button"
          class="inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-semibold transition-colors
            {sigIntact
              ? 'border-emerald-200 bg-emerald-50 text-emerald-700 hover:bg-emerald-100 dark:border-emerald-900/60 dark:bg-emerald-950/60 dark:text-emerald-300'
              : 'border-amber-200 bg-amber-50 text-amber-800 hover:bg-amber-100 dark:border-amber-900/60 dark:bg-amber-950/60 dark:text-amber-300'}"
          on:click={() => (showSignatureModal = true)}
        >
          {#if sigIntact}
            <ShieldCheck size={13} />
          {:else}
            <ShieldAlert size={13} />
          {/if}
          <span>{signatureReport.signatures.length} E-İmza Tespit Edildi · Detaylar</span>
        </button>
      {/if}
    </div>

    <div class="flex items-center gap-1.5">
      <div class="flex rounded-lg bg-zinc-200/80 p-0.5 dark:bg-zinc-800">
        <button
          type="button"
          class="rounded-md px-2.5 py-1 text-[11px] font-semibold transition-all cursor-pointer
            {mode === 'encrypt' ? 'bg-white text-zinc-900 shadow-xs dark:bg-zinc-700 dark:text-white' : 'text-zinc-500 dark:text-zinc-400 hover:text-zinc-800'}"
          on:click={() => (mode = "encrypt")}
        >
          Şifrele
        </button>
        <button
          type="button"
          class="rounded-md px-2.5 py-1 text-[11px] font-semibold transition-all cursor-pointer
            {mode === 'decrypt' ? 'bg-white text-zinc-900 shadow-xs dark:bg-zinc-700 dark:text-white' : 'text-zinc-500 dark:text-zinc-400 hover:text-zinc-800'}"
          on:click={() => (mode = "decrypt")}
        >
          Şifre Kaldır
        </button>
        <button
          type="button"
          class="rounded-md px-2.5 py-1 text-[11px] font-semibold transition-all cursor-pointer
            {mode === 'sanitize' ? 'bg-white text-zinc-900 shadow-xs dark:bg-zinc-700 dark:text-white' : 'text-zinc-500 dark:text-zinc-400 hover:text-zinc-800'}"
          on:click={() => (mode = "sanitize")}
        >
          İz & Metadata Temizle
        </button>
      </div>
    </div>
  </div>
{/if}

<!-- 3 Modlu Akordiyon Alanı: Sol tarafta Aktif Kart, Sağ tarafta diğer 2 kompakt kart -->
<div class="mt-4 grid grid-cols-1 lg:grid-cols-12 gap-4 items-start max-w-6xl">
  <!-- AKTİF KART (Sol 7 kolon) -->
  <div class="lg:col-span-7">
    {#if mode === "encrypt"}
      <div class="flex flex-col justify-between rounded-2xl border-2 p-5 bg-white shadow-md ring-1 ring-indigo-500/30 border-indigo-500/80 dark:bg-zinc-900 transition-all">
        <div class="flex flex-col gap-4">
          <div class="flex items-center justify-between border-b border-zinc-100 pb-3 dark:border-zinc-800">
            <div class="flex items-center gap-3">
              <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-indigo-600 text-white shadow-xs">
                <Lock size={18} />
              </div>
              <div class="flex flex-col">
                <h3 class="font-bold text-sm text-zinc-900 dark:text-zinc-100">Şifrele</h3>
                <span class="text-xs text-zinc-500 dark:text-zinc-400">
                  Belgeyi parola ile koruyun ve kullanım izinlerini yönetin
                </span>
              </div>
            </div>
            <span class="flex items-center gap-1.5 rounded-full bg-indigo-50 px-2.5 py-1 text-[11px] font-bold text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300">
              <span class="h-1.5 w-1.5 rounded-full bg-indigo-600 animate-pulse"></span>
              Aktif
            </span>
          </div>

          <label class="flex flex-col gap-1 text-xs font-medium text-zinc-600 dark:text-zinc-400">
            Kullanıcı şifresi (belgeyi açmak için)
            <input type="password" class={inputCls} placeholder="Açılış şifresi girin..." bind:value={userPassword} />
          </label>

          <label class="flex flex-col gap-1 text-xs font-medium text-zinc-600 dark:text-zinc-400">
            Yönetici / Sahip şifresi (izinleri değiştirmek için — boş bırakılırsa açılış şifresi kullanılır)
            <input type="password" class={inputCls} placeholder="Sahip şifresi (isteğe bağlı)..." bind:value={ownerPassword} />
          </label>

          <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-3.5 dark:border-zinc-800 dark:bg-zinc-800/40">
            <span class="text-xs font-bold text-zinc-800 dark:text-zinc-200 mb-2 block">Şifreleme Standardı</span>
            <div class="flex flex-col sm:flex-row gap-3">
              <label class="flex items-center gap-2 text-xs font-medium text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="radio" bind:group={algorithm} value="aes256" class="text-indigo-600" />
                AES-256 (Önerilen, Askeri Düzey Güvenlik)
              </label>
              <label class="flex items-center gap-2 text-xs font-medium text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="radio" bind:group={algorithm} value="aes128" class="text-indigo-600" />
                AES-128 (Geniş Uyumluluk)
              </label>
            </div>
          </div>

          <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-3.5 dark:border-zinc-800 dark:bg-zinc-800/40">
            <span class="text-xs font-bold text-zinc-800 dark:text-zinc-200 mb-2.5 block">Belge İzinleri</span>
            <div class="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
              <label class="flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="checkbox" bind:checked={allowPrint} class="rounded text-indigo-600" />
                <span>Yazdırmaya İzin Ver</span>
              </label>
              <label class="flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="checkbox" bind:checked={allowCopy} class="rounded text-indigo-600" />
                <span>Metin / Görsel Kopyalamaya İzin Ver</span>
              </label>
              <label class="flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="checkbox" bind:checked={allowModify} class="rounded text-indigo-600" />
                <span>Sayfa / İçerik Değiştirmeye İzin Ver</span>
              </label>
              <label class="flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="checkbox" bind:checked={allowAnnotate} class="rounded text-indigo-600" />
                <span>Yorum & Form Doldurmaya İzin Ver</span>
              </label>
            </div>
          </div>
        </div>

        <div class="pt-4 mt-3 border-t border-zinc-100 dark:border-zinc-800">
          <ActionButton
            label="Şifrele ve Kaydet"
            {busy}
            disabled={!input || !userPassword}
            onClick={() => run("encrypt")}
          />
        </div>
      </div>
    {:else if mode === "decrypt"}
      <div class="flex flex-col justify-between rounded-2xl border-2 p-5 bg-white shadow-md ring-1 ring-indigo-500/30 border-indigo-500/80 dark:bg-zinc-900 transition-all">
        <div class="flex flex-col gap-4">
          <div class="flex items-center justify-between border-b border-zinc-100 pb-3 dark:border-zinc-800">
            <div class="flex items-center gap-3">
              <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-indigo-600 text-white shadow-xs">
                <LockOpen size={18} />
              </div>
              <div class="flex flex-col">
                <h3 class="font-bold text-sm text-zinc-900 dark:text-zinc-100">Şifre Kaldır</h3>
                <span class="text-xs text-zinc-500 dark:text-zinc-400">
                  Parola korumalı PDF belgesinin şifresini kaldırın
                </span>
              </div>
            </div>
            <span class="flex items-center gap-1.5 rounded-full bg-indigo-50 px-2.5 py-1 text-[11px] font-bold text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300">
              <span class="h-1.5 w-1.5 rounded-full bg-indigo-600 animate-pulse"></span>
              Aktif
            </span>
          </div>

          <label class="flex flex-col gap-1 text-xs font-medium text-zinc-600 dark:text-zinc-400">
            Mevcut şifre
            <input type="password" class={inputCls} placeholder="Açılış şifresi girin..." bind:value={userPassword} />
          </label>

          <div class="flex items-center gap-2 rounded-xl border border-zinc-200 bg-zinc-50/50 p-3 text-[11px] text-zinc-500 dark:border-zinc-800 dark:bg-zinc-800/40 dark:text-zinc-400">
            <ShieldCheck size={16} class="shrink-0 text-emerald-600 dark:text-emerald-400" />
            <span>Belgenin mevcut açılış şifresini girerek parola korumasını ve kısıtlamaları tamamen kaldırabilirsiniz.</span>
          </div>
        </div>

        <div class="pt-4 mt-3 border-t border-zinc-100 dark:border-zinc-800">
          <ActionButton
            label="Şifreyi Kaldır"
            {busy}
            disabled={!input || !userPassword}
            onClick={() => run("decrypt")}
          />
        </div>
      </div>
    {:else}
      <!-- İZ & METADATA TEMİZLEYİCİ (SANITIZER) KARTI -->
      <div class="flex flex-col justify-between rounded-2xl border-2 p-5 bg-white shadow-md ring-1 ring-indigo-500/30 border-indigo-500/80 dark:bg-zinc-900 transition-all">
        <div class="flex flex-col gap-4">
          <div class="flex items-center justify-between border-b border-zinc-100 pb-3 dark:border-zinc-800">
            <div class="flex items-center gap-3">
              <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-indigo-600 text-white shadow-xs">
                <Sparkles size={18} />
              </div>
              <div class="flex flex-col">
                <h3 class="font-bold text-sm text-zinc-900 dark:text-zinc-100">
                  İz & Metadata Temizle (Sanitize)
                </h3>
                <span class="text-xs text-zinc-500 dark:text-zinc-400">
                  Yazar adı, yazılım bilgisi, XMP, gizli JavaScript ve dosya parmak izini kazır
                </span>
              </div>
            </div>
            <span class="flex items-center gap-1.5 rounded-full bg-indigo-50 px-2.5 py-1 text-[11px] font-bold text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300">
              <span class="h-1.5 w-1.5 rounded-full bg-indigo-600 animate-pulse"></span>
              Aktif
            </span>
          </div>

          {#if !input}
            <div class="rounded-xl border border-dashed border-zinc-300 bg-zinc-50/50 p-5 text-center text-xs text-zinc-500 dark:border-zinc-700 dark:bg-zinc-800/30 dark:text-zinc-400">
              Yukarıdan bir PDF belgesi seçtiğinizde belgedeki tüm gizli metadata verileri ve e-imza durumu otomatik olarak taranacaktır.
            </div>
          {:else if inspectionEncrypted}
            <div class="flex items-center justify-between gap-3 rounded-xl border border-amber-200 bg-amber-50 p-3.5 text-xs text-amber-800 dark:border-amber-900/60 dark:bg-amber-950/40 dark:text-amber-300">
              <span>Bu belge şifreli olduğu için metadata taraması yapılamadı.</span>
              <button
                type="button"
                class="shrink-0 rounded-lg bg-amber-600 px-3 py-1.5 text-xs font-semibold text-white hover:bg-amber-500"
                on:click={unlockForInspection}
              >
                Parola Gir ve Tara
              </button>
            </div>
          {:else if metadataReport}
            <!-- E-İmza Uyarısı -->
            {#if signatureReport?.has_signatures || metadataReport.has_signatures}
              <div class="flex items-start gap-2.5 rounded-xl border border-amber-300 bg-amber-50 p-3.5 text-xs text-amber-900 dark:border-amber-900/70 dark:bg-amber-950/40 dark:text-amber-200">
                <AlertTriangle size={18} class="mt-0.5 shrink-0 text-amber-600 dark:text-amber-400" />
                <div class="space-y-1">
                  <p class="font-bold">Bu belgede E-İmza / Mali Mühür tespit edildi!</p>
                  <p class="text-[11px] leading-relaxed">
                    Metadata ve gizli veri temizliği yapısal değişiklik ürettiği için, yeni oluşturulacak çıktı dosyasında mevcut kriptografik e-imza <strong>geçersiz hale gelir</strong>. Orijinal dosyanıza dokunulmaz.
                  </p>
                  {#if signatureReport?.has_signatures}
                    <button
                      type="button"
                      class="mt-1 inline-flex items-center gap-1 font-semibold underline hover:no-underline"
                      on:click={() => (showSignatureModal = true)}
                    >
                      <FileSignature size={13} /> İmza ve Sertifika Detaylarını İncele
                    </button>
                  {/if}
                </div>
              </div>
            {/if}

            <!-- Özet Kutucukları -->
            <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-center text-xs">
              <div class="rounded-xl border border-zinc-200 bg-zinc-50/70 p-2.5 dark:border-zinc-800 dark:bg-zinc-800/40">
                <div class="text-base font-bold text-indigo-600 dark:text-indigo-400">
                  {metadataReport.info_fields.length}
                </div>
                <div class="text-[10px] text-zinc-500">Belge Alanı (Info)</div>
              </div>
              <div class="rounded-xl border border-zinc-200 bg-zinc-50/70 p-2.5 dark:border-zinc-800 dark:bg-zinc-800/40">
                <div class="text-base font-bold {metadataReport.has_xmp_metadata ? 'text-amber-600 dark:text-amber-400' : 'text-emerald-600 dark:text-emerald-400'}">
                  {metadataReport.has_xmp_metadata ? "Var" : "Temiz"}
                </div>
                <div class="text-[10px] text-zinc-500">XMP Katmanı</div>
              </div>
              <div class="rounded-xl border border-zinc-200 bg-zinc-50/70 p-2.5 dark:border-zinc-800 dark:bg-zinc-800/40">
                <div class="text-base font-bold {metadataReport.has_javascript ? 'text-rose-600 dark:text-rose-400' : 'text-emerald-600 dark:text-emerald-400'}">
                  {metadataReport.has_javascript ? "Tespit" : "Yok"}
                </div>
                <div class="text-[10px] text-zinc-500">Gömülü Script</div>
              </div>
              <div class="rounded-xl border border-zinc-200 bg-zinc-50/70 p-2.5 dark:border-zinc-800 dark:bg-zinc-800/40">
                <div class="text-base font-bold text-zinc-700 dark:text-zinc-200">
                  {metadataReport.embedded_files_count} / {metadataReport.annotations_count}
                </div>
                <div class="text-[10px] text-zinc-500">Ek Dosya / Not</div>
              </div>
            </div>

            <!-- Bulunan Metadata Listesi -->
            {#if metadataReport.info_fields.length > 0}
              <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-3 dark:border-zinc-800 dark:bg-zinc-800/30">
                <p class="mb-2 text-[11px] font-bold uppercase tracking-wider text-zinc-500">
                  Dosya İçinde Bulunan Gizli Bilgiler
                </p>
                <div class="max-h-40 space-y-1.5 overflow-y-auto pr-1 text-xs">
                  {#each metadataReport.info_fields as mf}
                    <div class="flex items-start justify-between gap-2 rounded-lg bg-white px-2.5 py-1.5 border border-zinc-100 dark:bg-zinc-900 dark:border-zinc-800">
                      <span class="font-semibold text-zinc-600 dark:text-zinc-400 shrink-0">{mf.label}:</span>
                      <span class="truncate font-mono text-[11px] text-zinc-800 dark:text-zinc-200" title={mf.value}>
                        {mf.value}
                      </span>
                    </div>
                  {/each}
                </div>
              </div>
            {:else if totalLeakItems === 0}
              <div class="flex items-center gap-2 rounded-xl border border-emerald-200 bg-emerald-50 p-3 text-xs font-medium text-emerald-700 dark:border-emerald-900/60 dark:bg-emerald-950/40 dark:text-emerald-300">
                <CheckCircle2 size={16} class="shrink-0" />
                <span>Belgede görünür Info/XMP/Script izi bulunmadı; yine de belge kimliği (/ID) sıfırlanarak temizlenebilir.</span>
              </div>
            {/if}

            <!-- Derin Temizlik Seçenekleri -->
            <div class="rounded-xl border border-zinc-200 bg-zinc-50/50 p-3.5 dark:border-zinc-800 dark:bg-zinc-800/40 space-y-2">
              <span class="text-xs font-bold text-zinc-800 dark:text-zinc-200 block">Ek Temizlik Seçenekleri</span>
              <label class="flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="checkbox" bind:checked={removeAnnotations} class="rounded text-indigo-600" />
                <span>Sayfa üzerindeki yorum, not ve işaret katmanlarını kaldır ({metadataReport.annotations_count} adet)</span>
              </label>
              <label class="flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300 cursor-pointer">
                <input type="checkbox" bind:checked={flattenForms} class="rounded text-indigo-600" />
                <span>AcroForm etkileşim alanlarını ve aksiyonları devre dışı bırak ({metadataReport.form_fields_count} alan)</span>
              </label>
            </div>
          {/if}
        </div>

        <div class="pt-4 mt-3 border-t border-zinc-100 dark:border-zinc-800">
          <ActionButton
            label="Gizli Verileri Kazı ve Temiz Kaydet"
            {busy}
            disabled={!input || inspectionEncrypted}
            onClick={() => run("sanitize")}
          />
        </div>
      </div>
    {/if}
  </div>

  <!-- KAPALI KOMPAKT KARTLAR (Sağ 5 kolon) -->
  <div class="lg:col-span-5 flex flex-col gap-3">
    {#if mode !== "encrypt"}
      <div
        role="button"
        tabindex="0"
        class="group flex flex-col justify-between rounded-2xl border-2 p-5 bg-zinc-50/70 hover:bg-white hover:border-indigo-400/70 dark:bg-zinc-900/50 dark:hover:bg-zinc-900 border-zinc-200 dark:border-zinc-800 transition-all cursor-pointer shadow-xs hover:shadow-md"
        on:click={() => (mode = "encrypt")}
        on:keydown={(e) => e.key === "Enter" && (mode = "encrypt")}
      >
        <div class="flex items-center justify-between gap-3">
          <div class="flex items-center gap-3 min-w-0">
            <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-zinc-200/80 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400 group-hover:bg-indigo-600 group-hover:text-white transition-colors">
              <Lock size={18} />
            </div>
            <div class="flex flex-col min-w-0">
              <h3 class="font-bold text-sm text-zinc-700 dark:text-zinc-300 group-hover:text-zinc-900 dark:group-hover:text-white transition-colors">
                Şifrele
              </h3>
              <span class="text-xs text-zinc-500 dark:text-zinc-400">
                Belgeyi parola ile koruyun ve kullanım izinlerini yönetin
              </span>
            </div>
          </div>
          <div class="flex items-center gap-1.5 rounded-lg bg-zinc-200/70 px-3 py-1.5 text-xs font-bold text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300 group-hover:bg-indigo-600 group-hover:text-white transition-all shrink-0">
            <span>Aç</span>
            <ChevronDown size={14} />
          </div>
        </div>
      </div>
    {/if}

    {#if mode !== "decrypt"}
      <div
        role="button"
        tabindex="0"
        class="group flex flex-col justify-between rounded-2xl border-2 p-5 bg-zinc-50/70 hover:bg-white hover:border-indigo-400/70 dark:bg-zinc-900/50 dark:hover:bg-zinc-900 border-zinc-200 dark:border-zinc-800 transition-all cursor-pointer shadow-xs hover:shadow-md"
        on:click={() => (mode = "decrypt")}
        on:keydown={(e) => e.key === "Enter" && (mode = "decrypt")}
      >
        <div class="flex items-center justify-between gap-3">
          <div class="flex items-center gap-3 min-w-0">
            <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-zinc-200/80 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400 group-hover:bg-indigo-600 group-hover:text-white transition-colors">
              <LockOpen size={18} />
            </div>
            <div class="flex flex-col min-w-0">
              <h3 class="font-bold text-sm text-zinc-700 dark:text-zinc-300 group-hover:text-zinc-900 dark:group-hover:text-white transition-colors">
                Şifre Kaldır
              </h3>
              <span class="text-xs text-zinc-500 dark:text-zinc-400">
                Parola korumalı PDF belgesinin şifresini kaldırın
              </span>
            </div>
          </div>
          <div class="flex items-center gap-1.5 rounded-lg bg-zinc-200/70 px-3 py-1.5 text-xs font-bold text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300 group-hover:bg-indigo-600 group-hover:text-white transition-all shrink-0">
            <span>Aç</span>
            <ChevronDown size={14} />
          </div>
        </div>
      </div>
    {/if}

    {#if mode !== "sanitize"}
      <div
        role="button"
        tabindex="0"
        class="group flex flex-col justify-between rounded-2xl border-2 p-5 bg-zinc-50/70 hover:bg-white hover:border-indigo-400/70 dark:bg-zinc-900/50 dark:hover:bg-zinc-900 border-zinc-200 dark:border-zinc-800 transition-all cursor-pointer shadow-xs hover:shadow-md"
        on:click={() => (mode = "sanitize")}
        on:keydown={(e) => e.key === "Enter" && (mode = "sanitize")}
      >
        <div class="flex items-center justify-between gap-3">
          <div class="flex items-center gap-3 min-w-0">
            <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-zinc-200/80 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-400 group-hover:bg-indigo-600 group-hover:text-white transition-colors">
              <Sparkles size={18} />
            </div>
            <div class="flex flex-col min-w-0">
              <h3 class="font-bold text-sm text-zinc-700 dark:text-zinc-300 group-hover:text-zinc-900 dark:group-hover:text-white transition-colors">
                İz & Metadata Temizle (Sanitize)
              </h3>
              <span class="text-xs text-zinc-500 dark:text-zinc-400">
                Yazar adı, program, XMP ve gizli verileri tek tıkla kazıyın
              </span>
            </div>
          </div>
          <div class="flex items-center gap-1.5 rounded-lg bg-zinc-200/70 px-3 py-1.5 text-xs font-bold text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300 group-hover:bg-indigo-600 group-hover:text-white transition-all shrink-0">
            <span>Aç</span>
            <ChevronDown size={14} />
          </div>
        </div>
      </div>
    {/if}
  </div>
</div>

{#if showSignatureModal && signatureReport && input}
  <SignatureBadgeModal
    docName={baseName(input)}
    result={signatureReport}
    onClose={() => (showSignatureModal = false)}
  />
{/if}
