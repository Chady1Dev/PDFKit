<script lang="ts">
  import { ChevronRight } from "@lucide/svelte";
  import { t } from "../../i18n";
  import type { OutlineItem } from "../../pdf";

  export let items: OutlineItem[];
  export let onOpen: (item: OutlineItem) => void;
  export let depth = 0;

  $: open = items.map((item) => item.open);
</script>

<ul class="flex flex-col gap-px" role={depth === 0 ? "tree" : "group"}>
  {#each items as item, i}
    <li role="treeitem" aria-expanded={item.items.length > 0 ? open[i] : undefined} aria-selected="false">
      <div class="flex items-start" style="padding-left: {Math.min(depth, 6) * 12}px;">
        {#if item.items.length > 0}
          <button
            type="button"
            class="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded text-zinc-400 hover:bg-zinc-200 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
            aria-label={open[i] ? $t("Alt başlıkları gizle") : $t("Alt başlıkları göster")}
            on:click={() => (open[i] = !open[i])}
          >
            <ChevronRight size={12} class="transition-transform duration-100 {open[i] ? 'rotate-90' : ''}" />
          </button>
        {:else}
          <span class="w-5 shrink-0"></span>
        {/if}
        <button
          type="button"
          class="min-w-0 flex-1 rounded px-1 py-0.5 text-left text-xs leading-snug text-zinc-700 hover:bg-indigo-50 hover:text-indigo-700 disabled:cursor-default disabled:hover:bg-transparent disabled:hover:text-zinc-700 dark:text-zinc-300 dark:hover:bg-indigo-950/50 dark:hover:text-indigo-300 dark:disabled:hover:text-zinc-300
            {item.bold ? 'font-semibold' : ''} {item.italic ? 'italic' : ''}"
          disabled={!item.dest}
          title={item.title}
          on:click={() => onOpen(item)}
        >
          <span class="line-clamp-3 break-words">{item.title || "…"}</span>
        </button>
      </div>
      {#if item.items.length > 0 && open[i]}
        <svelte:self items={item.items} {onOpen} depth={depth + 1} />
      {/if}
    </li>
  {/each}
</ul>
