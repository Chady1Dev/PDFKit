<script lang="ts">
  import { Highlighter, Underline, Strikethrough, Copy } from "@lucide/svelte";
  import { t } from "../../i18n";

  export let selectedText = "";
  export let selectedTextRect: { left: number; top: number; width: number; height: number } | null = null;
  export let onApplyTextAction: (action: "highlight" | "underline" | "strikethrough") => void;
  export let onCopySelectedText: () => void;
</script>

{#if selectedText && selectedTextRect}
  <div
    class="fixed z-50 flex items-center gap-1 rounded-xl border border-zinc-200 dark:border-zinc-700 bg-white/95 dark:bg-zinc-900/95 p-1 shadow-2xl backdrop-blur-md animate-in fade-in zoom-in-95 duration-150 text-xs"
    style="left: {selectedTextRect.left}px; top: {Math.max(10, selectedTextRect.top - 40)}px; transform: translateX(-50%);"
  >
    <button
      class="flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-amber-50 text-amber-600 dark:hover:bg-amber-950/40 font-medium transition-colors"
      title={$t("Seçili metni vurgula")}
      on:click={() => onApplyTextAction("highlight")}
    >
      <Highlighter size={13} />
      <span>{$t("Vurgula")}</span>
    </button>
    <button
      class="flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-rose-50 text-rose-600 dark:hover:bg-rose-950/40 font-medium transition-colors"
      title={$t("Seçili metnin altını çiz")}
      on:click={() => onApplyTextAction("underline")}
    >
      <Underline size={13} />
      <span>{$t("Altını Çiz")}</span>
    </button>
    <button
      class="flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-zinc-100 text-zinc-700 dark:hover:bg-zinc-800 dark:text-zinc-200 font-medium transition-colors"
      title={$t("Seçili metnin üstünü çiz")}
      on:click={() => onApplyTextAction("strikethrough")}
    >
      <Strikethrough size={13} />
      <span>{$t("Üstünü Çiz")}</span>
    </button>
    <div class="h-3.5 w-px bg-zinc-200 dark:bg-zinc-700"></div>
    <button
      class="flex items-center gap-1 px-2 py-1 rounded-lg hover:bg-zinc-100 text-zinc-600 dark:hover:bg-zinc-800 dark:text-zinc-300 font-medium transition-colors"
      title={$t("Panoya kopyala (Ctrl+C)")}
      on:click={onCopySelectedText}
    >
      <Copy size={13} />
      <span>{$t("Kopyala")}</span>
    </button>
  </div>
{/if}
