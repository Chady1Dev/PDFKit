<script lang="ts">
  import { ChevronDown, FileText, Printer, Save } from "@lucide/svelte";
  import { t } from "../../i18n";

  export let open: boolean;
  export let busy: boolean;
  export let hasUnsavedChanges: boolean;
  export let onSave: () => void;
  export let onSaveAs: () => void;
  export let onExport: () => void;
  export let onPrint: () => void;
</script>

<div class="relative inline-flex items-center rounded-xl bg-indigo-600 text-white shadow-md shadow-indigo-500/20 {hasUnsavedChanges ? 'ring-2 ring-indigo-400 ring-offset-1 dark:ring-offset-zinc-900' : ''}">
  <button
    type="button"
    class="flex h-8 w-7 items-center justify-center rounded-l-xl border-r border-indigo-500/40 hover:bg-indigo-700 active:bg-indigo-800 transition-colors"
    title={$t("Dışa Aktarma ve Farklı Kaydet Seçenekleri")}
    on:click|stopPropagation={() => (open = !open)}
  >
    <ChevronDown size={14} class="transition-transform duration-150 {open ? 'rotate-180' : ''}" />
  </button>

  <button
    type="button"
    class="flex h-8 items-center gap-1.5 px-3 rounded-r-xl hover:bg-indigo-700 active:bg-indigo-800 text-xs font-semibold transition-colors disabled:opacity-50"
    disabled={busy}
    on:click={onSave}
    title={$t("Kaydet (Ctrl+S)")}
  >
    <Save size={14} class={hasUnsavedChanges ? "text-amber-300" : ""} />
    <span>{busy ? $t("Kaydediliyor...") : $t("Kaydet")}</span>
    {#if hasUnsavedChanges}
      <span class="h-1.5 w-1.5 rounded-full bg-amber-400 shrink-0" title={$t("Kaydedilmemiş değişiklikler var")}></span>
    {/if}
  </button>

  {#if open}
    <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
    <div
      class="fixed inset-0 z-40"
      on:click={() => (open = false)}
    ></div>
    <div class="absolute right-0 top-full mt-1.5 z-50 w-64 rounded-xl border border-zinc-200 bg-white p-1.5 shadow-2xl dark:border-zinc-700 dark:bg-zinc-800 text-zinc-800 dark:text-zinc-200 text-xs font-medium animate-in fade-in zoom-in-95 duration-100">
      <button
        class="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 hover:bg-indigo-50 hover:text-indigo-600 dark:hover:bg-indigo-950/40 dark:hover:text-indigo-300 transition-colors"
        on:click={() => {
          open = false;
          onExport();
        }}
      >
        <FileText size={16} class="text-blue-600 shrink-0" />
        <div class="text-left">
          <div class="font-bold">{$t("Dönüştür (DOCX, XLSX, Görsel...)")}</div>
          <div class="text-[10px] text-zinc-400">{$t("PDF'i farklı dosya formatlarına aktar")}</div>
        </div>
      </button>

      <button
        class="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 hover:bg-zinc-100 dark:hover:bg-zinc-700/60 transition-colors"
        on:click={() => {
          open = false;
          onSaveAs();
        }}
      >
        <Save size={16} class="text-emerald-600 shrink-0" />
        <div class="text-left">
          <div class="font-semibold">{$t("Farklı Kaydet (PDF)...")}</div>
          <div class="text-[10px] text-zinc-400">{$t("Yeni dosya adı ile kaydet (Ctrl+Shift+S)")}</div>
        </div>
      </button>

      <button
        class="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-2 hover:bg-zinc-100 dark:hover:bg-zinc-700/60 transition-colors"
        on:click={() => {
          open = false;
          onPrint();
        }}
      >
        <Printer size={16} class="text-zinc-500 shrink-0" />
        <div class="text-left">
          <div class="font-semibold">{$t("Yazdır...")}</div>
          <div class="text-[10px] text-zinc-400">{$t("Yazıcıya gönder (Ctrl+P)")}</div>
        </div>
      </button>
    </div>
  {/if}
</div>
