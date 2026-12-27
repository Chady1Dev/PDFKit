<script lang="ts">
  import { ChevronLeft, ChevronRight, ZoomIn, ZoomOut, X } from "@lucide/svelte";
  import type { OpenDocument } from "../../docStore";
  import { t } from "../../i18n";

  export let activeDoc: OpenDocument | null = null;
  export let isReadingMode = false;
  export let onSetPage: (p: number) => void;
  export let onChangeZoom: (delta: number) => void;
  export let onToggleReadingMode: () => void;
</script>

{#if isReadingMode && activeDoc}
  <div class="fixed top-4 left-1/2 -translate-x-1/2 z-50 flex items-center gap-3 px-4 py-2 rounded-2xl bg-zinc-900/90 text-white shadow-2xl backdrop-blur-md border border-white/10 text-xs">
    <button
      class="flex items-center gap-1 rounded-lg px-2 py-1 hover:bg-white/10 disabled:opacity-30"
      disabled={activeDoc.currentPage <= 1}
      on:click={() => onSetPage(activeDoc.currentPage - 1)}
    >
      <ChevronLeft size={16} />
    </button>
    <span class="font-medium">{$t("Sayfa {page} / {total}", { page: activeDoc.currentPage, total: activeDoc.pageCount })}</span>
    <button
      class="flex items-center gap-1 rounded-lg px-2 py-1 hover:bg-white/10 disabled:opacity-30"
      disabled={activeDoc.currentPage >= activeDoc.pageCount}
      on:click={() => onSetPage(activeDoc.currentPage + 1)}
    >
      <ChevronRight size={16} />
    </button>
    <div class="h-4 w-px bg-white/20"></div>
    <button class="p-1 hover:bg-white/10 rounded" title={$t("Uzaklaştır")} on:click={() => onChangeZoom(-0.2)}>
      <ZoomOut size={15} />
    </button>
    <span class="font-mono text-[11px]">{$t("%{percent}", { percent: Math.round(activeDoc.scale * 100) })}</span>
    <button class="p-1 hover:bg-white/10 rounded" title={$t("Yakınlaştır")} on:click={() => onChangeZoom(0.2)}>
      <ZoomIn size={15} />
    </button>
    <div class="h-4 w-px bg-white/20"></div>
    <button
      class="flex items-center gap-1.5 rounded-lg bg-white/10 hover:bg-white/20 px-2.5 py-1 font-semibold transition-colors"
      on:click={onToggleReadingMode}
      title={$t("Okuma modundan çık (Esc)")}
    >
      <X size={14} /> {$t("Çıkış (Esc)")}
    </button>
  </div>
{/if}

{#if !isReadingMode && activeDoc}
  <div class="flex items-center justify-center gap-4 border-t border-zinc-200 bg-white px-4 py-1.5 text-xs text-zinc-600 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300 shrink-0">
    <button
      class="flex items-center gap-1 rounded-lg px-2 py-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
      disabled={activeDoc.currentPage <= 1}
      on:click={() => onSetPage(activeDoc.currentPage - 1)}
    >
      <ChevronLeft size={16} /> {$t("Önceki")}
    </button>

    <span class="font-medium">{$t("Sayfa {page} / {total}", { page: activeDoc.currentPage, total: activeDoc.pageCount })}</span>

    <button
      class="flex items-center gap-1 rounded-lg px-2 py-1 hover:bg-zinc-100 disabled:opacity-30 dark:hover:bg-zinc-800"
      disabled={activeDoc.currentPage >= activeDoc.pageCount}
      on:click={() => onSetPage(activeDoc.currentPage + 1)}
    >
      {$t("Sonraki")} <ChevronRight size={16} />
    </button>
  </div>
{/if}
