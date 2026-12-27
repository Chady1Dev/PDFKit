<script lang="ts">
  import { Check, ChevronDown } from "@lucide/svelte";
  import type { Writable } from "svelte/store";
  import type { Annotation } from "../../docStore";
  import type { StyleUpdates } from "../../editor/annotationOps";
  import { isDarkColor } from "../../editor/geometry";
  import type { ToolSettings } from "../../editor/types";
  import { msg, t } from "../../i18n";

  export let tools: Writable<ToolSettings>;
  export let open: boolean;
  export let selectedIds: string[];
  /** Annotations of the current page. A selection can outlive a page change by scrolling. */
  export let annotations: Annotation[];
  /** Also applies a changed setting to the selected annotations. */
  export let onStyleChange: (updates: StyleUpdates) => void;

  // 7 x 3 swatches as in Adobe Acrobat
  const swatches: string[][] = [
    ["#1373e8", "#068a1c", "#ffc100", "#ff6200", "#db3425", "#c037c4", "#9643fc"],
    ["#38e5ff", "#c5fb72", "#fcf485", "#ffa97b", "#f86464", "#fb88ff", "#dcaaff"],
    ["#ffffff", "#cccccc", "#aaaaaa", "#767676", "#444444", "#333333", "#000000"],
  ];

  /** Popover title by tool. Tools that are not listed have no style of their own. */
  const toolTitles: Record<string, string> = {
    rect: msg("Dikdörtgen rengi"),
    circle: msg("Daire rengi"),
    arrow: msg("Ok rengi"),
    line: msg("Çizgi rengi"),
    text: msg("Metin rengi"),
    pen: msg("Kalem rengi"),
  };
  const defaultTitle = msg("Stil ve Renk");

  // Pen drawings are stored as "stroke" annotations.
  const annotationTitle = (type?: string) => toolTitles[type === "stroke" ? "pen" : type ?? ""];

  $: lastSelected = annotations.find((a) => a.id === selectedIds[selectedIds.length - 1]);
  $: title = annotationTitle(lastSelected?.type) || toolTitles[$tools.tool] || defaultTitle;
  $: hasSelectedText = annotations.some((a) => a.type === "text" && selectedIds.includes(a.id));

  /** Moves the popover sideways if the toolbar has wrapped and it would be cut off. */
  function keepInView(node: HTMLElement) {
    const area = node.closest("main")?.getBoundingClientRect();
    if (!area) return;
    const box = node.getBoundingClientRect();
    const margin = 8;
    const overRight = Math.max(0, box.right - (area.right - margin));
    const overLeft = Math.max(0, area.left + margin - (box.left - overRight));
    if (overRight || overLeft) node.style.marginLeft = `${overLeft - overRight}px`;
  }

  function setFillColor(color: string) {
    $tools.fillColor = color;
    onStyleChange({ fillColor: color });
  }

  function setStrokeColor(color: string) {
    $tools.color = color;
    onStyleChange({ color });
  }

  function setStrokeWidth(width: number) {
    $tools.strokeWidth = width;
    onStyleChange({ strokeWidth: width });
  }
</script>

{#if $tools.tool in toolTitles || selectedIds.length > 0}
  <div id="style-popover-container" class="relative">
    <button
      class="flex items-center gap-1.5 rounded-lg border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 px-2.5 py-1 text-xs font-medium text-zinc-700 dark:text-zinc-200 hover:bg-zinc-50 dark:hover:bg-zinc-700/60 shadow-xs transition-all {open ? 'ring-2 ring-indigo-500' : ''}"
      title={$t("Renk ve Çizim Stili Paneli")}
      on:click|stopPropagation={() => (open = !open)}
    >
      <!-- Dual swatch indicator (fill inside, border outside) -->
      <span
        class="relative flex h-3.5 w-3.5 items-center justify-center rounded-full border border-zinc-300 dark:border-zinc-600 shadow-inner overflow-hidden"
        style="background-color: {$tools.fillColor !== 'transparent' ? $tools.fillColor : '#ffffff'}"
      >
        {#if $tools.fillColor === 'transparent'}
          <span class="absolute h-0.5 w-4 rotate-45 bg-rose-500"></span>
        {/if}
        <span class="h-1.5 w-1.5 rounded-full border border-black/20" style="background-color: {$tools.color}"></span>
      </span>
      <span>{$t("Stil")}</span>
      <ChevronDown size={11} class="text-zinc-400 transition-transform {open ? 'rotate-180' : ''}" />
    </button>

    {#if open}
      <div
        use:keepInView
        class="absolute left-0 top-full mt-2 w-64 rounded-xl border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 p-3 shadow-2xl z-50 text-xs"
      >
        <!-- Title -->
        <div class="text-[13px] font-semibold text-zinc-800 dark:text-zinc-100 mb-2">
          {$t(title)}
        </div>

        <!-- Tabs: fill / stroke -->
        <div class="flex items-center gap-4 text-xs mb-3 border-b border-zinc-100 dark:border-zinc-800 pb-1">
          <button
            type="button"
            class="transition-colors pb-1 {$tools.styleTab === 'fill' ? 'font-semibold text-zinc-900 dark:text-white border-b-2 border-zinc-900 dark:border-white' : 'text-zinc-500 hover:text-zinc-800 dark:text-zinc-400'}"
            on:click={() => ($tools.styleTab = 'fill')}
          >
            {$t("Doldur")}
          </button>
          <button
            type="button"
            class="transition-colors pb-1 {$tools.styleTab === 'stroke' ? 'font-semibold text-zinc-900 dark:text-white border-b-2 border-zinc-900 dark:border-white' : 'text-zinc-500 hover:text-zinc-800 dark:text-zinc-400'}"
            on:click={() => ($tools.styleTab = 'stroke')}
          >
            {$t("Kenarlık")}
          </button>
        </div>

        <!-- Fill -->
        {#if $tools.styleTab === 'fill'}
          <button
            type="button"
            class="w-full mb-2.5 flex items-center justify-between px-2 py-1 rounded-md border text-[11px] transition-all {$tools.fillColor === 'transparent' ? 'border-indigo-500 bg-indigo-50 text-indigo-700 font-medium dark:bg-indigo-950/60 dark:text-indigo-300' : 'border-zinc-200 dark:border-zinc-700 hover:bg-zinc-50 dark:hover:bg-zinc-800 text-zinc-600 dark:text-zinc-300'}"
            on:click={() => setFillColor('transparent')}
          >
            <span class="flex items-center gap-1.5">
              <span class="h-3.5 w-3.5 rounded-full border border-dashed border-zinc-400 flex items-center justify-center text-[10px] text-zinc-400 font-bold">∅</span>
              {$t("Saydam (İçini Doldurma)")}
            </span>
            {#if $tools.fillColor === 'transparent'}
              <Check size={13} class="text-indigo-600 dark:text-indigo-400" />
            {/if}
          </button>

          <div class="grid grid-cols-7 gap-1.5 mb-3">
            {#each swatches as row}
              {#each row as color}
                <button
                  type="button"
                  class="relative h-6 w-6 rounded border border-black/15 flex items-center justify-center transition-transform hover:scale-110 active:scale-95 shadow-xs"
                  style="background-color: {color};"
                  title={color}
                  on:click={() => setFillColor(color)}
                >
                  {#if $tools.fillColor.toLowerCase() === color.toLowerCase()}
                    <Check size={14} class="{isDarkColor(color) ? 'text-white' : 'text-zinc-900'} stroke-[3]" />
                  {/if}
                </button>
              {/each}
            {/each}
          </div>
        {:else}
          <!-- Stroke -->
          <div class="grid grid-cols-7 gap-1.5 mb-3">
            {#each swatches as row}
              {#each row as color}
                <button
                  type="button"
                  class="relative h-6 w-6 rounded border border-black/15 flex items-center justify-center transition-transform hover:scale-110 active:scale-95 shadow-xs"
                  style="background-color: {color};"
                  title={color}
                  on:click={() => setStrokeColor(color)}
                >
                  {#if $tools.color.toLowerCase() === color.toLowerCase()}
                    <Check size={14} class="{isDarkColor(color) ? 'text-white' : 'text-zinc-900'} stroke-[3]" />
                  {/if}
                </button>
              {/each}
            {/each}
          </div>

          <!-- Line width presets -->
          <div class="mb-3 pt-1 border-t border-zinc-100 dark:border-zinc-800">
            <div class="flex items-center justify-between text-[11px] font-medium text-zinc-600 dark:text-zinc-400 mb-1.5">
              <span>{$t("Çizgi Kalınlığı")}</span>
              <span class="font-mono text-zinc-500">{$tools.strokeWidth}px</span>
            </div>
            <div class="grid grid-cols-5 gap-1">
              {#each [1, 2, 3, 5, 8] as w}
                <button
                  type="button"
                  class="py-0.5 rounded text-[11px] font-medium border text-center transition-all {$tools.strokeWidth === w ? 'border-indigo-600 bg-indigo-50 text-indigo-700 font-semibold dark:bg-indigo-950 dark:text-indigo-300' : 'border-zinc-200 dark:border-zinc-700 text-zinc-600 dark:text-zinc-400 hover:bg-zinc-50 dark:hover:bg-zinc-800'}"
                  on:click={() => setStrokeWidth(w)}
                >
                  {w}px
                </button>
              {/each}
            </div>
          </div>
        {/if}

        <!-- Opacity -->
        <div class="pt-2 border-t border-zinc-100 dark:border-zinc-800">
          <div class="flex items-center justify-between text-xs text-zinc-700 dark:text-zinc-300 mb-1.5">
            <span class="text-[11px] font-medium">{$t("Opaklık")}</span>
            <span class="font-mono text-[11px] text-zinc-500 dark:text-zinc-400">{$tools.opacity}%</span>
          </div>
          <input
            type="range"
            min="10"
            max="100"
            step="1"
            bind:value={$tools.opacity}
            on:input={() => onStyleChange({ opacity: $tools.opacity / 100 })}
            class="h-1.5 w-full accent-zinc-800 dark:accent-indigo-500 cursor-pointer"
          />
        </div>
      </div>
    {/if}
  </div>
{/if}

{#if $tools.tool === "text" || hasSelectedText}
  <select
    bind:value={$tools.fontSize}
    on:change={() => onStyleChange({ fontSize: $tools.fontSize })}
    class="rounded border border-zinc-200 bg-white px-1.5 py-0.5 text-xs dark:border-zinc-700 dark:bg-zinc-800 dark:text-white"
  >
    <option value={12}>12 pt</option>
    <option value={14}>14 pt</option>
    <option value={18}>18 pt</option>
    <option value={24}>24 pt</option>
    <option value={32}>32 pt</option>
  </select>
{/if}
