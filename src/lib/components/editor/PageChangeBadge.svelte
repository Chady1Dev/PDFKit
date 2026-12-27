<script lang="ts">
  import { ChevronDown, ChevronUp } from "@lucide/svelte";
  import { t } from "../../i18n";

  export let page: number;
  export let pageCount: number;
  export let direction: "down" | "up" | null;
</script>

<div class="pointer-events-none sticky top-2 z-40 mx-auto w-fit flex items-center gap-2 px-3.5 py-1.5 rounded-full bg-zinc-900/90 text-white text-xs font-semibold shadow-xl backdrop-blur-md transition-all">
  {#if direction === "down"}
    <ChevronDown size={14} class="text-indigo-400 animate-bounce" />
  {:else if direction === "up"}
    <ChevronUp size={14} class="text-indigo-400 animate-bounce" />
  {/if}
  <span>{$t("Sayfa {page} / {total}", { page, total: pageCount })}</span>
</div>
