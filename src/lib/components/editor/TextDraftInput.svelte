<script lang="ts">
  import { Check, X } from "@lucide/svelte";
  import type { Writable } from "svelte/store";
  import type { TextDraftController } from "../../editor/textDraft";
  import { shiftIntoPage, textSize } from "../../editor/textLayout";
  import type { Size, ToolSettings } from "../../editor/types";
  import { t } from "../../i18n";

  export let textDraft: TextDraftController;
  export let tools: Writable<ToolSettings>;
  export let scale: number;
  /** Page size on screen and in PDF points. */
  export let width: number;
  export let height: number;
  export let pageSize: Size;
  export let onCommit: () => void;

  const draft = textDraft.draft;
  /** Room for the text cursor and the padding of the input. */
  const INPUT_EXTRA = 24;

  let boxWidth = 0;
  let boxHeight = 0;

  $: fontSize = Math.max(8, Math.round($tools.fontSize * scale));
  $: inputWidth = textSize($draft.value || $t("Metin yazın..."), fontSize).width + INPUT_EXTRA;
  $: left = ($draft.x / pageSize.width) * width;
  $: top = ($draft.y / pageSize.height) * height;
  $: shift = shiftIntoPage({ x: left, y: top, width: boxWidth, height: boxHeight }, { width, height }, 4);
</script>

<!-- Placed in page proportions, so that zooming keeps it in place, and never beyond the page -->
<!-- svelte-ignore a11y-no-static-element-interactions -->
<div
  bind:offsetWidth={boxWidth}
  bind:offsetHeight={boxHeight}
  class="absolute z-30 flex w-max items-center gap-1 rounded-xl border-2 border-purple-500 p-1.5 shadow-xl backdrop-blur-md"
  style="left: {left + shift.x}px; top: {top + shift.y}px; max-width: {width - 8}px; background-color: rgba(255, 255, 255, 0.85);"
  on:mousedown|stopPropagation
>
  <input
    use:textDraft.attachInput
    bind:value={$draft.value}
    placeholder={$t("Metin yazın...")}
    class="min-w-0 rounded border-none bg-transparent px-2 py-0.5 font-medium outline-none text-zinc-900"
    style="width: {inputWidth}px; font-size: {fontSize}px; color: {$tools.color}; font-family: sans-serif;"
    on:keydown={(e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        onCommit();
      }
    }}
  />
  <button
    class="shrink-0 rounded-lg p-1 text-emerald-600 hover:bg-emerald-100/60"
    title={$t("Onayla (Enter)")}
    on:mousedown|preventDefault
    on:click|stopPropagation={onCommit}
  >
    <Check size={16} />
  </button>
  <button
    class="shrink-0 rounded-lg p-1 text-rose-500 hover:bg-rose-100/60"
    title={$t("İptal (Esc)")}
    on:mousedown|preventDefault
    on:click|stopPropagation={textDraft.close}
  >
    <X size={16} />
  </button>
</div>
