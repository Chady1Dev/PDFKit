<script lang="ts">
  import {
    ArrowUpRight, Check, ChevronDown, Circle, Eraser, FileSignature, Highlighter, Minus, MousePointer,
    PanelLeftClose, PanelLeftOpen, PenLine, ShieldAlert, Square, Stamp, Strikethrough, Type, Underline,
  } from "@lucide/svelte";
  import type { Writable } from "svelte/store";
  import type { SignatureVerificationResult } from "../../api";
  import type { OpenDocument } from "../../docStore";
  import type { ToolbarMenus } from "../../editor/toolbarMenus";
  import type { ShapeToolType, TextMarkupAction, ToolSettings } from "../../editor/types";
  import { msg, t } from "../../i18n";
  import { overallTone, toneClass, toneHoverClass, toneIcon, toneLabel } from "../../signatureStatus";

  export let doc: OpenDocument;
  export let tools: Writable<ToolSettings>;
  export let menus: ToolbarMenus;
  export let showSidebar: boolean;
  /** Text selected on the page. With a selection, the highlighter button marks it at once. */
  export let selectedText: string;
  export let signatureResult: SignatureVerificationResult | null;
  export let onApplyTextAction: (action: TextMarkupAction) => void;
  export let onAddSignature: () => void;
  export let onRemoveWatermark: () => void;
  export let onShowSignatures: () => void;

  const shapes: { id: ShapeToolType; label: string; title: string; icon: typeof Square }[] = [
    { id: "rect", label: msg("Kutu"), title: msg("Kutu (Dörtgen) Çiz"), icon: Square },
    { id: "circle", label: msg("Daire"), title: msg("Daire Çiz"), icon: Circle },
    { id: "arrow", label: msg("Ok"), title: msg("Ok Çiz"), icon: ArrowUpRight },
    { id: "line", label: msg("Çizgi"), title: msg("Çizgi Çiz"), icon: Minus },
  ];

  $: currentShape = shapes.find((s) => s.id === $tools.shapeTool)!;
  $: isShapeTool = shapes.some((s) => s.id === $tools.tool);

  function selectShape(shape: ShapeToolType) {
    $tools.shapeTool = shape;
    $tools.tool = shape;
    menus.shape = false;
  }
</script>

<div class="flex flex-wrap items-center gap-1">
  <!-- Sidebar toggle -->
  <button
    class="flex items-center gap-1 rounded-lg p-1.5 text-zinc-500 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800 mr-1"
    title={showSidebar ? $t("Kenar Çubuğunu Gizle") : $t("Kenar Çubuğunu Göster")}
    on:click={() => (showSidebar = !showSidebar)}
  >
    {#if showSidebar}<PanelLeftClose size={16} />{:else}<PanelLeftOpen size={16} />{/if}
  </button>

  <div class="h-4 w-px bg-zinc-200 dark:bg-zinc-800 mr-1"></div>

  <!-- Select -->
  <button
    class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-all {$tools.tool === 'select' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
    title={$t("Seç / Taşı (Çoklu seçim için CTRL + Tık)")}
    on:click={() => ($tools.tool = "select")}
  >
    <MousePointer size={14} /> {$t("Seç")}
  </button>

  <!-- Text -->
  <button
    class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-all {$tools.tool === 'text' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
    title={$t("Metin Ekle")}
    on:click={() => { $tools.tool = "text"; }}
  >
    <Type size={14} /> {$t("Metin")}
  </button>

  <!-- Pen -->
  <button
    class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-all {$tools.tool === 'pen' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
    title={$t("Serbest Kalem")}
    on:click={() => ($tools.tool = "pen")}
  >
    <PenLine size={14} /> {$t("Kalem")}
  </button>

  <!-- Highlighter with a menu for text markup -->
  <div id="highlighter-dropdown-container" class="relative inline-flex items-center">
    <button
      class="flex items-center gap-1 rounded-l-lg px-2 py-1 text-xs font-medium transition-all {$tools.tool === 'highlighter' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
      title={selectedText ? $t("Seçili metni sarı ile vurgula") : $t("Fosforlu Vurgulayıcı")}
      on:click={() => {
        if (selectedText) {
          onApplyTextAction("highlight");
        } else {
          $tools.tool = "highlighter";
        }
      }}
    >
      <Highlighter size={14} /> {$t("Vurgula")}
    </button>
    <button
      class="flex items-center justify-center rounded-r-lg px-1 py-1 text-xs font-medium border-l border-zinc-200 dark:border-zinc-700 transition-all {$tools.tool === 'highlighter' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
      title={$t("Vurgulama ve Metin Biçimlendirme Seçenekleri")}
      on:click|stopPropagation={() => (menus.highlighter = !menus.highlighter)}
    >
      <ChevronDown size={11} class="transition-transform {menus.highlighter ? 'rotate-180' : ''}" />
    </button>

    {#if menus.highlighter}
      <div
        class="absolute left-0 top-full mt-1.5 w-48 rounded-xl border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 p-1.5 shadow-xl z-50 text-xs"
      >
        <button
          class="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700 {$tools.tool === 'highlighter' ? 'font-semibold text-indigo-600 dark:text-indigo-400' : ''}"
          on:click={() => { $tools.tool = 'highlighter'; menus.highlighter = false; }}
        >
          <Highlighter size={14} />
          <span>{$t("Fosforlu Kalem")}</span>
        </button>
        <div class="h-px bg-zinc-100 dark:bg-zinc-700 my-1"></div>
        <div class="text-[10px] font-semibold text-zinc-400 dark:text-zinc-500 uppercase px-2 py-0.5">{$t("Seçili Metin İçin")}</div>
        <button
          class="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700"
          on:click={() => { onApplyTextAction('highlight'); menus.highlighter = false; }}
        >
          <Highlighter size={14} class="text-amber-500" />
          <span>{$t("Metni Vurgula")}</span>
        </button>
        <button
          class="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700"
          on:click={() => { onApplyTextAction('underline'); menus.highlighter = false; }}
        >
          <Underline size={14} class="text-rose-500" />
          <span>{$t("Altını Çiz")}</span>
        </button>
        <button
          class="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700"
          on:click={() => { onApplyTextAction('strikethrough'); menus.highlighter = false; }}
        >
          <Strikethrough size={14} class="text-zinc-500" />
          <span>{$t("Üstünü Çiz")}</span>
        </button>
      </div>
    {/if}
  </div>

  <!-- Eraser with a menu for mode and size -->
  <div id="eraser-dropdown-container" class="relative inline-flex items-center">
    <button
      class="flex items-center gap-1 rounded-l-lg px-2 py-1 text-xs font-medium transition-all {$tools.tool === 'eraser' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
      title={$t("Silgi")}
      on:click={() => { $tools.tool = "eraser"; menus.eraser = false; }}
    >
      <Eraser size={14} /> {$t("Silgi")}
    </button>
    <button
      class="flex items-center justify-center rounded-r-lg px-1 py-1 text-xs font-medium border-l border-zinc-200 dark:border-zinc-700 transition-all {$tools.tool === 'eraser' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
      title={$t("Silgi Modu ve Boyut Ayarları")}
      on:click|stopPropagation={() => (menus.eraser = !menus.eraser)}
    >
      <ChevronDown size={11} class="transition-transform {menus.eraser ? 'rotate-180' : ''}" />
    </button>

    {#if menus.eraser}
      <div
        class="absolute left-0 top-full mt-1.5 w-52 rounded-xl border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 p-2 shadow-xl z-50 text-xs"
      >
        <div class="text-[11px] font-semibold text-zinc-500 uppercase tracking-wider mb-1 px-1">{$t("Silgi Modu")}</div>
        <div class="space-y-1 mb-2">
          <button
            class="flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-left text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700/60 {$tools.eraserMode === 'object' ? 'bg-indigo-50 font-semibold text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : ''}"
            on:click={() => { $tools.eraserMode = 'object'; $tools.tool = 'eraser'; menus.eraser = false; }}
          >
            <div>
              <div class="font-medium">{$t("Bölgesel")}</div>
              <div class="text-[10px] text-zinc-400 font-normal">{$t("Çizilen objeyi tek tıkla siler")}</div>
            </div>
            {#if $tools.eraserMode === 'object'}<Check size={13} class="text-indigo-600 dark:text-indigo-400" />{/if}
          </button>

          <button
            class="flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-left text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700/60 {$tools.eraserMode === 'precision' ? 'bg-indigo-50 font-semibold text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : ''}"
            on:click={() => { $tools.eraserMode = 'precision'; $tools.tool = 'eraser'; }}
          >
            <div>
              <div class="font-medium">{$t("Hassas")}</div>
              <div class="text-[10px] text-zinc-400 font-normal">{$t("Kendi çizimlerinizi fırçayla siler")}</div>
            </div>
            {#if $tools.eraserMode === 'precision'}<Check size={13} class="text-indigo-600 dark:text-indigo-400" />{/if}
          </button>

          <button
            class="flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-left text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700/60 {$tools.eraserMode === 'whiteout' ? 'bg-indigo-50 font-semibold text-indigo-700 dark:bg-indigo-950 dark:text-indigo-300' : ''}"
            on:click={() => { $tools.eraserMode = 'whiteout'; $tools.tool = 'eraser'; }}
          >
            <div>
              <div class="font-medium">{$t("Daksil")}</div>
              <div class="text-[10px] text-zinc-400 font-normal">{$t("Alanı beyazlatır (görsel gizler, metin altta kalır)")}</div>
            </div>
            {#if $tools.eraserMode === 'whiteout'}<Check size={13} class="text-indigo-600 dark:text-indigo-400" />{/if}
          </button>
        </div>

        {#if $tools.eraserMode === 'precision' || $tools.eraserMode === 'whiteout'}
          <div class="pt-2 border-t border-zinc-100 dark:border-zinc-700">
            <div class="flex items-center justify-between text-xs text-zinc-600 dark:text-zinc-400 mb-1">
              <span class="text-[11px] font-medium">{$t("Silgi Boyutu:")}</span>
              <span class="font-mono text-[11px]">{$tools.eraserSize}px</span>
            </div>
            <input
              type="range"
              min="8"
              max="80"
              step="2"
              bind:value={$tools.eraserSize}
              class="h-1.5 w-full accent-indigo-600 cursor-pointer"
            />
          </div>
        {/if}
      </div>
    {/if}
  </div>

  <!-- Shapes: the button repeats the last shape, the menu picks another -->
  <div id="shape-dropdown-container" class="relative inline-flex items-center">
    <button
      class="flex items-center gap-1 rounded-l-lg px-2 py-1 text-xs font-medium transition-all {isShapeTool ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
      title={$t(currentShape.title)}
      on:click={() => { $tools.tool = $tools.shapeTool; menus.shape = false; }}
    >
      <svelte:component this={currentShape.icon} size={14} /> <span>{$t(currentShape.label)}</span>
    </button>
    <button
      class="flex items-center justify-center rounded-r-lg px-1 py-1 text-xs font-medium border-l border-zinc-200 dark:border-zinc-700 transition-all {isShapeTool ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
      title={$t("Şekil Seçenekleri (Kutu, Daire, Ok, Çizgi)")}
      on:click|stopPropagation={() => (menus.shape = !menus.shape)}
    >
      <ChevronDown size={11} class="transition-transform {menus.shape ? 'rotate-180' : ''}" />
    </button>

    {#if menus.shape}
      <div
        class="absolute left-0 top-full mt-1.5 w-36 rounded-xl border border-zinc-200 dark:border-zinc-700 bg-white dark:bg-zinc-800 p-1 shadow-xl z-50 text-xs"
      >
        {#each shapes as shape}
          <button
            class="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-700/60 {$tools.shapeTool === shape.id ? 'font-semibold text-indigo-600 dark:text-indigo-400 bg-indigo-50/50 dark:bg-indigo-950/40' : ''}"
            on:click={() => selectShape(shape.id)}
          >
            <span class="flex items-center gap-2"><svelte:component this={shape.icon} size={14} /> {$t(shape.label)}</span>
            {#if $tools.shapeTool === shape.id}<Check size={13} class="text-indigo-600 dark:text-indigo-400" />{/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Document actions: redact, sign, remove watermark -->
  <button
    class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-medium transition-all {$tools.tool === 'redact' ? 'bg-indigo-600 text-white shadow' : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
    title={$t("Sansürle / Karart (Özel verileri gizle)")}
    on:click={() => ($tools.tool = "redact")}
  >
    <ShieldAlert size={14} class="text-rose-500" /> {$t("Sansür")}
  </button>

  <button
    class="flex items-center gap-1 rounded-lg bg-indigo-50 px-2 py-1 text-xs font-semibold text-indigo-700 hover:bg-indigo-100 dark:bg-indigo-950 dark:text-indigo-300 dark:hover:bg-indigo-900"
    title={$t("İmza Ekle")}
    on:click={() => onAddSignature()}
  >
    <FileSignature size={14} /> {$t("İmza##button")}
  </button>

  <button
    class="flex items-center gap-1 rounded-lg px-2 py-1 text-xs font-semibold transition-all {doc.cleanPdfBytes ? 'bg-zinc-100 text-zinc-400 dark:bg-zinc-800/80 dark:text-zinc-500 cursor-not-allowed opacity-60' : 'bg-rose-50 text-rose-700 hover:bg-rose-100 dark:bg-rose-950 dark:text-rose-300 dark:hover:bg-rose-900'}"
    title={doc.cleanPdfBytes ? $t("Bu belgedeki filigran zaten temizlendi (Eski haline dönmek için Ctrl+Z yapabilirsiniz)") : $t("Filigranı Kaldır")}
    disabled={!!doc.cleanPdfBytes}
    on:click={onRemoveWatermark}
  >
    {#if doc.cleanPdfBytes}
      <Check size={14} class="text-emerald-500" /> {$t("Filigran Kaldırıldı##button")}
    {:else}
      <Stamp size={14} /> {$t("Filigranı Kaldır##button")}
    {/if}
  </button>

  {#if signatureResult?.has_signatures}
    {@const tone = overallTone(signatureResult.signatures)}
    <button
      type="button"
      class="flex items-center gap-1 rounded-lg border px-2 py-1 text-xs font-semibold transition-all shadow-xs
        {toneClass[tone]} {toneHoverClass[tone]}"
      title={$t("E-İmza / Mali Mühür sertifika detaylarını görüntüle")}
      on:click={() => onShowSignatures()}
    >
      <svelte:component this={toneIcon[tone]} size={14} />
      <span>{$t("E-İmza")}: {$t(toneLabel[tone])}</span>
    </button>
  {/if}
</div>
