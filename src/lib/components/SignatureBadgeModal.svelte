<script lang="ts">
  import {
    ShieldCheck,
    ShieldAlert,
    FileSignature,
    Clock,
    Building2,
    UserCheck,
    Hash,
    MapPin,
    Info,
    X,
  } from "@lucide/svelte";
  import type { SignatureVerificationResult } from "../api";

  export let docName = "";
  export let result: SignatureVerificationResult;
  export let onClose: () => void;

  $: allIntact =
    result.signatures.length > 0 &&
    result.signatures.every((s) => s.byte_range_valid && s.covers_whole_document);

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  }
</script>

<svelte:window on:keydown={handleKeyDown} />

<div class="fixed inset-0 z-[95] flex items-center justify-center bg-black/60 backdrop-blur-xs p-4">
  <div class="flex max-h-[85vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-zinc-200 bg-white shadow-2xl dark:border-zinc-800 dark:bg-zinc-900 animate-in fade-in zoom-in-95 duration-150">
    <!-- Header -->
    <div class="flex items-start justify-between gap-3 border-b border-zinc-200 px-5 py-4 dark:border-zinc-800">
      <div class="flex items-center gap-3 min-w-0">
        <div
          class="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl
            {allIntact
              ? 'bg-emerald-50 text-emerald-600 dark:bg-emerald-950/60 dark:text-emerald-400'
              : 'bg-amber-50 text-amber-600 dark:bg-amber-950/60 dark:text-amber-400'}"
        >
          {#if allIntact}
            <ShieldCheck size={22} />
          {:else}
            <ShieldAlert size={22} />
          {/if}
        </div>
        <div class="min-w-0">
          <div class="flex items-center gap-2">
            <h3 class="text-sm font-bold text-zinc-900 dark:text-zinc-100">
              E-İmza & Mali Mühür Doğrulama
            </h3>
            <span class="rounded-full bg-zinc-100 px-2 py-0.5 text-[10px] font-bold text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
              {result.signatures.length} İmza
            </span>
          </div>
          {#if docName}
            <p class="truncate text-xs font-mono text-zinc-500 dark:text-zinc-400" title={docName}>
              {docName}
            </p>
          {/if}
        </div>
      </div>

      <button
        type="button"
        class="rounded-lg p-1 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
        on:click={onClose}
        title="Kapat (Esc)"
      >
        <X size={16} />
      </button>
    </div>

    <!-- Signature Cards List -->
    <div class="flex-1 space-y-3 overflow-y-auto p-5">
      {#each result.signatures as sig, idx}
        <div class="rounded-xl border border-zinc-200 bg-zinc-50/70 p-4 dark:border-zinc-800 dark:bg-zinc-950/50">
          <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <FileSignature size={16} class="shrink-0 text-indigo-600 dark:text-indigo-400" />
              <span class="truncate text-sm font-bold text-zinc-900 dark:text-zinc-100">
                #{idx + 1} · {sig.signer_name}
              </span>
            </div>

            <div class="flex items-center gap-1.5">
              <span
                class="rounded-md px-2 py-0.5 text-[10px] font-bold
                  {sig.is_pades
                    ? 'bg-indigo-100 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300'
                    : 'bg-zinc-200 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300'}"
              >
                {sig.is_pades ? "PAdES (ETSI)" : sig.sub_filter}
              </span>
            </div>
          </div>

          <!-- Integrity Banner -->
          <div
            class="mb-3 flex items-center gap-2 rounded-lg px-3 py-2 text-xs font-semibold
              {sig.byte_range_valid && sig.covers_whole_document
                ? 'bg-emerald-50 text-emerald-700 border border-emerald-200 dark:bg-emerald-950/40 dark:text-emerald-300 dark:border-emerald-900/60'
                : sig.byte_range_valid
                ? 'bg-amber-50 text-amber-800 border border-amber-200 dark:bg-amber-950/40 dark:text-amber-300 dark:border-amber-900/60'
                : 'bg-rose-50 text-rose-700 border border-rose-200 dark:bg-rose-950/40 dark:text-rose-300 dark:border-rose-900/60'}"
          >
            {#if sig.byte_range_valid && sig.covers_whole_document}
              <ShieldCheck size={15} class="shrink-0" />
              <span>Belge bütünlüğü korundu — imzalandıktan sonra değiştirilmemiş.</span>
            {:else if sig.byte_range_valid}
              <ShieldAlert size={15} class="shrink-0" />
              <span>Bu imzadan sonra belgeye ek güncelleme veya başka bir imza eklenmiş.</span>
            {:else}
              <ShieldAlert size={15} class="shrink-0" />
              <span>İmza bayt aralığı geçersiz veya belge bütünlüğü bozulmuş.</span>
            {/if}
          </div>

          <div class="grid grid-cols-1 gap-2 text-xs sm:grid-cols-2">
            <div class="flex items-start gap-2">
              <UserCheck size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">İmzalayan</p>
                <p class="break-words font-medium text-zinc-800 dark:text-zinc-200">{sig.signer_name}</p>
              </div>
            </div>

            <div class="flex items-start gap-2">
              <Building2 size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">Sertifika Sağlayıcısı (CA)</p>
                <p class="break-words font-medium text-zinc-800 dark:text-zinc-200">{sig.issuer_name}</p>
              </div>
            </div>

            <div class="flex items-start gap-2">
              <Clock size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">İmza Zamanı</p>
                <p class="font-medium text-zinc-800 dark:text-zinc-200">
                  {sig.signing_time || "Zaman bilgisi bulunmuyor"}
                </p>
              </div>
            </div>

            <div class="flex items-start gap-2">
              <Hash size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">Sertifika Seri No / Alan</p>
                <p class="break-all font-mono text-[11px] text-zinc-700 dark:text-zinc-300">
                  {sig.serial_number || sig.field_name}
                </p>
              </div>
            </div>

            {#if sig.reason || sig.location}
              <div class="flex items-start gap-2 sm:col-span-2">
                <MapPin size={14} class="mt-0.5 shrink-0 text-zinc-400" />
                <div class="min-w-0">
                  <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">Neden & Konum</p>
                  <p class="text-zinc-700 dark:text-zinc-300">
                    {[sig.reason, sig.location].filter(Boolean).join(" • ")}
                  </p>
                </div>
              </div>
            {/if}
          </div>
        </div>
      {/each}

      <div class="flex items-start gap-2 rounded-xl border border-zinc-200 bg-zinc-50 px-3.5 py-2.5 text-[11px] text-zinc-500 dark:border-zinc-800 dark:bg-zinc-950/40 dark:text-zinc-400">
        <Info size={14} class="mt-0.5 shrink-0 text-indigo-500" />
        <span>
          <strong>Sıfır-Ağ Doğrulaması:</strong> PDFkit katı çevrimdışı gizlilik politikası gereği sertifika iptal listeleri (CRL/OCSP) için dış sunuculara bağlanmaz; dosya üzerindeki gömülü PKCS#7/PAdES yapısını ve bayt bütünlüğünü yerel olarak analiz eder.
        </span>
      </div>
    </div>

    <!-- Footer -->
    <div class="flex justify-end border-t border-zinc-200 px-5 py-3 dark:border-zinc-800">
      <button
        type="button"
        class="rounded-xl bg-zinc-900 px-4 py-2 text-xs font-semibold text-white hover:bg-zinc-800 dark:bg-zinc-100 dark:text-zinc-900 dark:hover:bg-white transition-colors"
        on:click={onClose}
      >
        Kapat
      </button>
    </div>
  </div>
</div>
