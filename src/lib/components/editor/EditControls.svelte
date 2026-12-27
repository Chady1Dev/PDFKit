<script lang="ts">
  import { Printer, Redo2, Search, Sparkles, Trash2, Undo2 } from "@lucide/svelte";
  import { t } from "../../i18n";

  export let canUndo: boolean;
  export let canRedo: boolean;
  export let selectedCount: number;
  export let showSearchBar: boolean;
  export let onUndo: () => void;
  export let onRedo: () => void;
  export let onDelete: () => void;
  export let onClearPage: () => void;
  export let onPrint: () => void;
</script>

<div class="h-4 w-px bg-zinc-200 dark:bg-zinc-800"></div>

<!-- History and deleting -->
<div class="flex items-center gap-0.5">
  <button
    class="rounded p-1 text-zinc-600 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800 disabled:opacity-30 disabled:pointer-events-none transition-colors"
    title={$t("Geri Al (Ctrl+Z)")}
    disabled={!canUndo}
    on:click={onUndo}
  >
    <Undo2 size={15} />
  </button>

  <button
    class="rounded p-1 text-zinc-600 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800 disabled:opacity-30 disabled:pointer-events-none transition-colors"
    title={$t("Yinele (Ctrl+Y)")}
    disabled={!canRedo}
    on:click={onRedo}
  >
    <Redo2 size={15} />
  </button>

  <button
    class="rounded p-1 transition-colors {selectedCount > 0 ? 'text-rose-600 hover:bg-rose-50 dark:hover:bg-rose-950/40 cursor-pointer' : 'text-zinc-400 opacity-40 cursor-not-allowed'}"
    title={selectedCount > 1 ? $t("{n} nesneyi sil (Delete)", { n: selectedCount }) : $t("Seçili objeyi sil (Delete)")}
    disabled={selectedCount === 0}
    on:click={onDelete}
  >
    <Trash2 size={15} />
  </button>

  <button
    class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium text-zinc-600 hover:bg-rose-50 hover:text-rose-600 dark:text-zinc-400 dark:hover:bg-rose-950/30 dark:hover:text-rose-400 transition-colors ml-0.5"
    title={$t("Bu sayfadaki çizimleri temizle")}
    on:click={onClearPage}
  >
    <Sparkles size={13} />
    <span>{$t("Sayfayı Temizle")}</span>
  </button>
</div>

<div class="h-4 w-px bg-zinc-200 dark:bg-zinc-800"></div>

<!-- Search and print -->
<div class="flex items-center gap-0.5">
  <button
    class="rounded p-1 transition-colors {showSearchBar ? 'bg-indigo-100 text-indigo-700 dark:bg-indigo-900/60 dark:text-indigo-300' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800'}"
    title={$t("Belge İçi Arama (Ctrl+F)")}
    on:click={() => (showSearchBar = !showSearchBar)}
  >
    <Search size={15} />
  </button>

  <button
    class="rounded p-1 text-zinc-600 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800 transition-colors"
    title={$t("Yazdır (Ctrl+P)")}
    on:click={() => onPrint()}
  >
    <Printer size={15} />
  </button>
</div>
