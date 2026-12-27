<script lang="ts">
  import { tick } from "svelte";
  import type { OpenDocument } from "../../docStore";
  import { t } from "../../i18n";
  import SidebarPageThumb from "../SidebarPageThumb.svelte";

  export let doc: OpenDocument;
  /** Raising these makes all thumbnails, or that of one page, render again. */
  export let docVersion: number;
  export let pageVersions: Record<number, number>;
  /** True while annotations are dragged; thumbnails are drop targets then. */
  export let isDragging: boolean;
  export let dropPage: number | null;
  export let onSelectPage: (page: number) => void;
  export let onDropTarget: (page: number | null) => void;
  export let onDrop: (page: number) => void;

  let shown = "";
  $: followPage(`${doc.id}-${doc.currentPage}`, doc.currentPage);

  /** Keeps the current page in sight, but lets the user look around the list otherwise. */
  async function followPage(key: string, page: number) {
    if (key === shown) return;
    shown = key;
    await tick();
    if (!isDragging) document.querySelector(`[data-page-thumb="${page}"]`)?.scrollIntoView({ block: "nearest" });
  }
</script>

{#each Array.from({ length: doc.pageCount }, (_, i) => i + 1) as p (doc.id + '-p-' + p)}
  {@const hasEdits = doc.annotations[p] && doc.annotations[p].length > 0}
  {@const isDragTarget = isDragging && dropPage === p}
  <button
    data-page-thumb={p}
    class="relative flex flex-col items-center rounded-lg border p-1 transition-all duration-150
      {isDragTarget
        ? 'border-indigo-600 bg-indigo-100 ring-2 ring-indigo-500 scale-[1.04] shadow-lg dark:bg-indigo-950/80 z-20'
        : doc.currentPage === p
          ? 'border-indigo-600 bg-indigo-50/70 shadow-sm ring-1 ring-indigo-500/30 dark:bg-indigo-950/40'
          : 'border-zinc-200 bg-white hover:border-zinc-300 dark:border-zinc-800 dark:bg-zinc-900'}"
    on:click={() => onSelectPage(p)}
    on:mouseenter={() => {
      if (isDragging && doc.currentPage !== p) onDropTarget(p);
    }}
    on:mouseleave={() => {
      if (isDragging && dropPage === p) onDropTarget(null);
    }}
    on:mouseup={() => {
      if (isDragging && doc.currentPage !== p) onDrop(p);
    }}
  >
    {#if isDragTarget}
      <div class="pointer-events-none absolute inset-0 z-30 flex flex-col items-center justify-center rounded-lg bg-indigo-600/85 text-white shadow-md backdrop-blur-[1px] animate-in fade-in zoom-in-95 duration-100">
        <span class="text-[11px] font-bold">{$t("Buraya Bırak")}</span>
        <span class="text-[9px] opacity-90">{$t("Sayfa {page}", { page: p })}</span>
      </div>
    {/if}
    <SidebarPageThumb
      page={p}
      handle={doc.handle}
      docVersion={docVersion}
      pageVersion={pageVersions[p] || 0}
      annotations={doc.annotations[p] || []}
    />
    <div class="mt-1 flex w-full items-center justify-between text-[10px] text-zinc-500 px-0.5">
      <span>{$t("s. {page}", { page: p })}</span>
      {#if hasEdits}
        <span class="h-2 w-2 rounded-full bg-indigo-500 shrink-0" title={$t("Düzenlendi")}></span>
      {/if}
    </div>
  </button>
{/each}
