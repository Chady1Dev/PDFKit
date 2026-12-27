<script lang="ts">
  import { t } from "../../i18n";

  export let ignoreCase = false;
  export let ignoreWhitespace = true;
  export let normalizeHyphenation = true;
  export let unicodeNormalization = true;
  export let normalizeLigatures = true;
  export let ignoreAntialiasing = true;
  export let visualTolerance = 24;

  export let colorDeleted = "#e11d48";
  export let colorAdded = "#059669";
  export let colorModified = "#d97706";
  export let colorVisual = "#7c3aed";

  export let onColorChange: () => void;
</script>

<div class="grid grid-cols-1 gap-4 rounded-xl border border-zinc-200 bg-white p-3.5 text-xs shadow-sm dark:border-zinc-800 dark:bg-zinc-900 md:grid-cols-3">
  <div class="space-y-1.5">
    <p class="font-semibold uppercase tracking-wider text-zinc-400">{$t("Metin Normalizasyonu")}</p>
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={ignoreCase} class="rounded text-indigo-600" />
      <span>{$t("Büyük/küçük harf farklarını yoksay (Türkçe İ/i, I/ı uyumlu)")}</span>
    </label>
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={ignoreWhitespace} class="rounded text-indigo-600" />
      <span>{$t("Çoklu boşluk ve satır sonu farklarını yoksay")}</span>
    </label>
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={normalizeHyphenation} class="rounded text-indigo-600" />
      <span>{$t("Satır sonu tire bölünmelerini birleştir")}</span>
    </label>
  </div>

  <div class="space-y-1.5">
    <p class="font-semibold uppercase tracking-wider text-zinc-400">{$t("Unicode, Ligatür & Görsel Eşik")}</p>
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={unicodeNormalization} class="rounded text-indigo-600" />
      <span>{$t("Unicode NFC normalizasyonu (Türkçe karakter korumalı)")}</span>
    </label>
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={normalizeLigatures} class="rounded text-indigo-600" />
      <span>{$t("Ligatürleri (ﬁ, ﬂ, ﬀ) ve OCR boşluklarını normalize et")}</span>
    </label>
    <label class="flex items-center gap-2">
      <input type="checkbox" bind:checked={ignoreAntialiasing} class="rounded text-indigo-600" />
      <span>{$t("Anti-aliasing kenar gürültüsünü filtrele")}</span>
    </label>
    <div class="flex items-center gap-2 pt-1">
      <span class="text-zinc-500">{$t("Piksel Toleransı: {value}", { value: visualTolerance })}</span>
      <input type="range" min="5" max="80" bind:value={visualTolerance} class="flex-1" />
    </div>
  </div>

  <div class="space-y-1.5">
    <p class="font-semibold uppercase tracking-wider text-zinc-400">{$t("Fark Vurgu Renkleri")}</p>
    <div class="grid grid-cols-2 gap-2">
      <label class="flex items-center gap-2">
        <input type="color" bind:value={colorDeleted} on:input={onColorChange} class="h-5 w-6 cursor-pointer rounded border-0" />
        <span>{$t("Silinen (Sol)")}</span>
      </label>
      <label class="flex items-center gap-2">
        <input type="color" bind:value={colorAdded} on:input={onColorChange} class="h-5 w-6 cursor-pointer rounded border-0" />
        <span>{$t("Eklenen (Sağ)")}</span>
      </label>
      <label class="flex items-center gap-2">
        <input type="color" bind:value={colorModified} on:input={onColorChange} class="h-5 w-6 cursor-pointer rounded border-0" />
        <span>{$t("Değişen / Biçim")}</span>
      </label>
      <label class="flex items-center gap-2">
        <input type="color" bind:value={colorVisual} on:input={onColorChange} class="h-5 w-6 cursor-pointer rounded border-0" />
        <span>{$t("Görsel / Grafik")}</span>
      </label>
    </div>
  </div>
</div>
