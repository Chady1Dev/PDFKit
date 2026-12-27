<script lang="ts">
  import {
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
  import { overallTone, signatureVerdict, toneClass, toneIcon } from "../signatureStatus";
  import { msg, t } from "../i18n";

  export let docName = "";
  export let result: SignatureVerificationResult;
  export let onClose: () => void;

  $: tone = overallTone(result.signatures);

  // Stand-ins of the core for missing data. Names from the document itself are
  // never looked up in the dictionary.
  const PLACEHOLDERS: string[] = [
    msg("Bilinmeyen İmza Sahibi"),
    msg("Sertifika Sağlayıcısı Okunamadı"),
    msg("Bilinmiyor"),
  ];
  const UNNAMED_FIELD = /^(İmza Alanı \(\d+:\d+\)|Sayısal İmza #\d+)$/; // i18n-ignore

  $: display = (text: string) => (PLACEHOLDERS.includes(text) || UNNAMED_FIELD.test(text) ? $t(text) : text);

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
          class="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl border {toneClass[tone]}"
        >
          <svelte:component this={toneIcon[tone]} size={22} />
        </div>
        <div class="min-w-0">
          <div class="flex items-center gap-2">
            <h3 class="text-sm font-bold text-zinc-900 dark:text-zinc-100">
              {$t("E-İmza & Mali Mühür Doğrulama")}
            </h3>
            <span class="rounded-full bg-zinc-100 px-2 py-0.5 text-[10px] font-bold text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
              {$t("{n} İmza", { n: result.signatures.length })}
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
        title={$t("Kapat (Esc)")}
      >
        <X size={16} />
      </button>
    </div>

    <!-- Signature Cards List -->
    <div class="flex-1 space-y-3 overflow-y-auto p-5">
      {#each result.signatures as sig, idx}
        {@const verdict = signatureVerdict(sig)}
        <div class="rounded-xl border border-zinc-200 bg-zinc-50/70 p-4 dark:border-zinc-800 dark:bg-zinc-950/50">
          <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 min-w-0">
              <FileSignature size={16} class="shrink-0 text-indigo-600 dark:text-indigo-400" />
              <span class="truncate text-sm font-bold text-zinc-900 dark:text-zinc-100">
                #{idx + 1} · {display(sig.signer_name)}
              </span>
            </div>

            <div class="flex items-center gap-1.5">
              <span
                class="rounded-md px-2 py-0.5 text-[10px] font-bold
                  {sig.is_pades
                    ? 'bg-indigo-100 text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300'
                    : 'bg-zinc-200 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300'}"
              >
                {sig.is_pades ? "PAdES (ETSI)" : display(sig.sub_filter)}
              </span>
            </div>
          </div>

          <!-- Verification result -->
          <div class="mb-3 flex items-start gap-2 rounded-lg border px-3 py-2 text-xs {toneClass[verdict.tone]}">
            <svelte:component this={toneIcon[verdict.tone]} size={15} class="mt-0.5 shrink-0" />
            <div class="min-w-0 space-y-0.5">
              <p class="font-semibold">{$t(verdict.message)}</p>
              {#if verdict.details.length > 0}
                <p class="text-[11px] opacity-90">{verdict.details.map((text) => $t(text)).join(" ")}</p>
              {/if}
            </div>
          </div>

          <div class="grid grid-cols-1 gap-2 text-xs sm:grid-cols-2">
            <div class="flex items-start gap-2">
              <UserCheck size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">
                  {sig.chain_status === "trusted" ? $t("İmzalayan") : $t("İmzalayan (kimliği doğrulanmadı)")}
                </p>
                <p class="break-words font-medium text-zinc-800 dark:text-zinc-200">{display(sig.signer_name)}</p>
              </div>
            </div>

            <div class="flex items-start gap-2">
              <Building2 size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">{$t("Sertifika Sağlayıcısı (CA)")}</p>
                <p class="break-words font-medium text-zinc-800 dark:text-zinc-200">{display(sig.issuer_name)}</p>
              </div>
            </div>

            <div class="flex items-start gap-2">
              <Clock size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">
                  {sig.sub_filter === "ETSI.RFC3161" ? $t("Zaman Damgası") : $t("İmza Zamanı (imzalayanın beyanı)")}
                </p>
                <p class="font-medium text-zinc-800 dark:text-zinc-200">
                  {sig.signing_time || $t("Zaman bilgisi bulunmuyor")}
                </p>
              </div>
            </div>

            <div class="flex items-start gap-2">
              <Hash size={14} class="mt-0.5 shrink-0 text-zinc-400" />
              <div class="min-w-0">
                <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">{$t("Sertifika Seri No / Alan")}</p>
                <p class="break-all font-mono text-[11px] text-zinc-700 dark:text-zinc-300">
                  {sig.serial_number || display(sig.field_name)}
                </p>
              </div>
            </div>

            {#if sig.reason || sig.location}
              <div class="flex items-start gap-2 sm:col-span-2">
                <MapPin size={14} class="mt-0.5 shrink-0 text-zinc-400" />
                <div class="min-w-0">
                  <p class="text-[10px] font-semibold uppercase tracking-wider text-zinc-400">{$t("Neden & Konum")}</p>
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
          <strong>{$t("Sıfır-Ağ Doğrulaması:")}</strong> {$t("İmza ve sertifika, internete bağlanmadan bu bilgisayardaki Windows güven deposuyla doğrulanır. Sertifikanın sonradan iptal edilip edilmediği (CRL/OCSP) çevrimiçi sorgu gerektirdiği için denetlenmez.")}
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
        {$t("Kapat")}
      </button>
    </div>
  </div>
</div>
