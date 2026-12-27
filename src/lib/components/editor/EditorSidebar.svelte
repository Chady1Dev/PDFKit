<script lang="ts">
  /**
   * Left sidebar: page thumbnails (the slot) and, for documents that have them, bookmarks.
   * Each tab keeps its own width, because titles need more room than thumbnails.
   */
  import { BookmarkIcon, Files } from "@lucide/svelte";
  import type { OpenDocument } from "../../docStore";
  import { t } from "../../i18n";
  import type { OutlineItem, PdfDocHandle } from "../../pdf";
  import { pushToast } from "../../stores";
  import OutlineTree from "./OutlineTree.svelte";

  type Tab = "pages" | "outline";
  const LIMITS: Record<Tab, { min: number; max: number }> = {
    pages: { min: 80, max: 220 },
    outline: { min: 160, max: 420 },
  };

  export let doc: OpenDocument;
  /** Width of the thumbnails tab. */
  export let width: number;
  export let onSelectPage: (page: number) => void;

  let outlineWidth = 240;
  let isResizing = false;
  let chosenTab: Tab = "pages";
  let outline: OutlineItem[] = [];

  $: loadOutline(doc.handle);
  $: tab = outline.length > 0 ? chosenTab : "pages";
  $: currentWidth = tab === "outline" ? outlineWidth : width;

  let outlineOf: PdfDocHandle | null = null;

  async function loadOutline(handle: PdfDocHandle) {
    if (handle === outlineOf) return;
    // Saving opens the same file again; keep showing its bookmarks meanwhile.
    if (handle.path !== outlineOf?.path) outline = [];
    outlineOf = handle;
    try {
      const items = await handle.getOutline();
      if (outlineOf === handle) outline = items;
    } catch (e) {
      console.warn("Bookmarks could not be read:", e);
    }
  }

  async function openItem(item: OutlineItem) {
    const page = await doc.handle.getDestinationPage(item.dest);
    if (page) onSelectPage(page);
    else pushToast($t("Bu yer iminin gösterdiği sayfa belgede bulunamadı."), "info");
  }

  function startResize(e: MouseEvent) {
    isResizing = true;
    const startX = e.clientX;
    const startWidth = currentWidth;
    const { min, max } = LIMITS[tab];

    function onMouseMove(ev: MouseEvent) {
      const next = Math.max(min, Math.min(max, startWidth + ev.clientX - startX));
      if (tab === "outline") outlineWidth = next;
      else width = next;
    }

    function onMouseUp() {
      isResizing = false;
      window.removeEventListener("mousemove", onMouseMove);
      window.removeEventListener("mouseup", onMouseUp);
    }

    window.addEventListener("mousemove", onMouseMove);
    window.addEventListener("mouseup", onMouseUp);
  }
</script>

<div
  class="relative flex shrink-0 flex-col border-r border-zinc-200 bg-zinc-50 dark:border-zinc-800 dark:bg-zinc-900/60 select-none transition-[width] duration-75"
  style="width: {currentWidth}px;"
>
  {#if outline.length > 0}
    <div class="flex shrink-0 gap-1 border-b border-zinc-200 p-1.5 dark:border-zinc-800" role="tablist">
      {#each [{ id: "pages", label: $t("Sayfalar"), icon: Files }, { id: "outline", label: $t("Yer imleri"), icon: BookmarkIcon }] as const as entry}
        <button
          type="button"
          role="tab"
          aria-selected={tab === entry.id}
          aria-label={entry.label}
          title={entry.label}
          class="flex flex-1 items-center justify-center rounded-md py-1 transition-colors
            {tab === entry.id
              ? 'bg-white text-indigo-600 shadow-xs dark:bg-zinc-800 dark:text-indigo-300'
              : 'text-zinc-500 hover:bg-zinc-200/60 dark:text-zinc-400 dark:hover:bg-zinc-800/60'}"
          on:click={() => (chosenTab = entry.id)}
        >
          <svelte:component this={entry.icon} size={14} />
        </button>
      {/each}
    </div>
  {/if}
  <!-- Both stay mounted, so that switching keeps thumbnails and scroll positions. -->
  <div class="min-h-0 flex-1 flex-col gap-1.5 overflow-y-auto p-2 {tab === 'pages' ? 'flex' : 'hidden'}">
    <slot />
  </div>
  {#if outline.length > 0}
    <div class="min-h-0 flex-1 overflow-y-auto p-1.5 {tab === 'outline' ? '' : 'hidden'}">
      <OutlineTree items={outline} onOpen={openItem} />
    </div>
  {/if}
</div>

<!-- Drag here to resize -->
<!-- svelte-ignore a11y-no-static-element-interactions -->
<div
  class="group relative -ml-1 z-10 w-2.5 cursor-col-resize hover:bg-indigo-500/20 active:bg-indigo-500/40 transition-colors flex items-center justify-center shrink-0 {isResizing ? 'bg-indigo-500/30' : ''}"
  on:mousedown={startResize}
  title={$t("Kenar çubuğunu genişletmek için sürükleyin")}
>
  <div class="h-8 w-0.5 rounded-full bg-zinc-300 group-hover:bg-indigo-500 dark:bg-zinc-700 transition-colors"></div>
</div>
