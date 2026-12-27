<script lang="ts">
  import { FileText, Plus, X } from "@lucide/svelte";
  import { activeDocId, openDocs } from "../../docStore";
  import { t } from "../../i18n";

  export let onCloseTab: (docId: string, e: MouseEvent) => void;
  export let onOpenFile: () => void;
</script>

<div class="flex items-center gap-1 border-b border-zinc-200 bg-zinc-200/70 px-2 pt-1.5 dark:border-zinc-800 dark:bg-zinc-900/90 shrink-0">
  <div class="flex flex-1 items-center gap-1 overflow-x-auto no-scrollbar">
    {#each $openDocs as d (d.id)}
      <div
        class="group flex max-w-[200px] items-center gap-1.5 rounded-t-lg border-t border-x px-3 py-1.5 text-xs font-medium transition-all cursor-pointer select-none
          {$activeDocId === d.id
            ? 'border-zinc-300 bg-white text-zinc-900 shadow-sm dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-100'
            : 'border-transparent bg-transparent text-zinc-500 hover:bg-zinc-300/50 hover:text-zinc-800 dark:text-zinc-400 dark:hover:bg-zinc-800/50'}"
        on:click={() => activeDocId.set(d.id)}
        role="button"
        tabindex="0"
        on:keydown={(e) => e.key === "Enter" && activeDocId.set(d.id)}
      >
        <FileText size={13} class={$activeDocId === d.id ? "text-indigo-600 dark:text-indigo-400" : "text-zinc-400"} />
        <span class="truncate">{d.name}</span>
        {#if d.hasUnsavedChanges}
          <span class="h-1.5 w-1.5 rounded-full bg-amber-500 shrink-0" title={$t("Kaydedilmemiş değişiklikler var")}></span>
        {/if}
        <button
          class="rounded p-0.5 opacity-60 hover:bg-zinc-200 hover:opacity-100 dark:hover:bg-zinc-700"
          title={$t("Sekmeyi Kapat")}
          on:click={(e) => onCloseTab(d.id, e)}
        >
          <X size={12} />
        </button>
      </div>
    {/each}
  </div>

  <button
    class="flex items-center gap-1 rounded-lg px-2.5 py-1 text-xs font-semibold text-zinc-600 hover:bg-zinc-300/60 dark:text-zinc-400 dark:hover:bg-zinc-800"
    title={$t("Yeni PDF Aç")}
    on:click={onOpenFile}
  >
    <Plus size={14} /> {$t("Yeni PDF Aç")}
  </button>
</div>
