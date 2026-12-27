<script lang="ts">
  import { Check, ChevronDown, ZoomIn, ZoomOut } from "@lucide/svelte";
  import { DEFAULT_SCALE } from "../../editor/viewport";
  import { t } from "../../i18n";

  export let scale: number;
  export let open: boolean;
  export let onZoomBy: (delta: number) => void;
  export let onZoomTo: (scale: number) => void;
  /** Resolve to false when nothing was fitted; the menu stays open then. */
  export let onFitWidth: () => Promise<boolean>;
  export let onFitPage: () => Promise<boolean>;

  function zoomToPreset(value: number) {
    onZoomTo(value);
    open = false;
  }

  async function fitToWidth() {
    if (await onFitWidth()) open = false;
  }

  async function fitToPage() {
    if (await onFitPage()) open = false;
  }
</script>

<div id="zoom-dropdown-container" class="relative flex items-center gap-0.5">
  <button class="rounded p-1 text-zinc-500 hover:bg-zinc-100 dark:hover:bg-zinc-800" title={$t("Uzaklaştır (Ctrl+-)")} on:click={() => onZoomBy(-0.2)}>
    <ZoomOut size={15} />
  </button>
  <div class="inline-flex items-center rounded border border-transparent hover:border-zinc-200 dark:hover:border-zinc-700 bg-zinc-50/50 hover:bg-zinc-100 dark:bg-zinc-800/40 dark:hover:bg-zinc-800 transition-colors">
    <button
      type="button"
      class="px-1.5 py-0.5 text-xs font-mono text-zinc-600 hover:text-indigo-600 dark:text-zinc-400 dark:hover:text-indigo-400 cursor-pointer active:scale-95 transition-colors font-medium"
      title={$t("Yakınlaştırmayı varsayılana sıfırla (%150)")}
      on:click={() => zoomToPreset(DEFAULT_SCALE)}
    >
      {$t("%{percent}", { percent: Math.round(scale * 100) })}
    </button>
    <button
      type="button"
      class="px-1 py-0.5 text-zinc-400 hover:text-zinc-600 dark:hover:text-zinc-200 cursor-pointer transition-colors"
      title={$t("Yakınlaştırma ve Sığdırma Seçenekleri")}
      on:click|stopPropagation={() => (open = !open)}
    >
      <ChevronDown size={10} />
    </button>
  </div>
  <button class="rounded p-1 text-zinc-500 hover:bg-zinc-100 dark:hover:bg-zinc-800" title={$t("Yakınlaştır (Ctrl++)")} on:click={() => onZoomBy(0.2)}>
    <ZoomIn size={15} />
  </button>

  {#if open}
    <div
      class="absolute left-1/2 -translate-x-1/2 top-full mt-1.5 w-44 rounded-xl border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 p-1.5 shadow-xl z-50 text-xs"
    >
      <div class="text-[10px] font-semibold text-zinc-400 dark:text-zinc-500 uppercase px-2 py-1">{$t("Sığdırma")}</div>
      <button
        class="flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700"
        on:click={fitToWidth}
      >
        <span>{$t("Genişliğe Sığdır")}</span>
      </button>
      <button
        class="flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700"
        on:click={fitToPage}
      >
        <span>{$t("Sayfaya Sığdır")}</span>
      </button>
      <div class="h-px bg-zinc-100 dark:bg-zinc-700 my-1"></div>
      <div class="text-[10px] font-semibold text-zinc-400 dark:text-zinc-500 uppercase px-2 py-1">{$t("Ön Ayarlar")}</div>
      {#each [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] as preset}
        <button
          class="flex w-full items-center justify-between rounded-lg px-2 py-1 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700 {Math.abs(scale - preset) < 0.05 ? 'font-bold text-indigo-600 dark:text-indigo-400' : ''}"
          on:click={() => zoomToPreset(preset)}
        >
          <span>{$t("%{percent}", { percent: Math.round(preset * 100) })}</span>
          {#if Math.abs(scale - preset) < 0.05}
            <Check size={12} />
          {/if}
        </button>
      {/each}
    </div>
  {/if}
</div>
