<script lang="ts">
  import {
    ChevronLeft, ChevronRight, ChevronsLeft, Search,
    AlertTriangle, Info, CheckCircle2, Sparkles
  } from "@lucide/svelte";
  import type {
    ComparisonResult,
    ComparisonSummary,
    DiffChangeItem,
  } from "../../api";
  import type { FilterCategory } from "../../compare/syncEngine";
  import { t } from "../../i18n";

  export let comparisonResult: ComparisonResult | null = null;
  export let filteredSummary: ComparisonSummary;
  export let filteredChanges: DiffChangeItem[] = [];
  export let filterButtons: { id: FilterCategory; label: string }[] = [];
  export let activeFilter: FilterCategory = "all";
  export let searchQuery = "";
  export let selectedChangeIndex = -1;
  export let getChangeColor: (item: DiffChangeItem) => string;

  export let onExportReport: (format: "json" | "csv" | "html") => void;
  export let onSelectFilter: (id: FilterCategory) => void;
  export let onSearchInput: () => void;
  export let onStepChange: (dir: "first" | "prev" | "next") => void;
  export let onSelectChange: (idx: number) => void;
</script>

<aside class="flex w-80 shrink-0 flex-col overflow-hidden rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900 xl:w-96">
  <div class="border-b border-zinc-200 p-3 dark:border-zinc-800">
    <div class="mb-2 flex items-center justify-between">
      <h3 class="text-xs font-bold uppercase tracking-wider text-zinc-700 dark:text-zinc-200">
        {$t("Sonuç Özeti ({count})", { count: filteredSummary.total_changes })}
      </h3>
      {#if comparisonResult}
        <div class="flex items-center gap-1">
          <button
            type="button"
            class="rounded border border-zinc-200 px-1.5 py-0.5 text-[10px] font-semibold hover:bg-zinc-100 dark:border-zinc-700 dark:hover:bg-zinc-800"
            on:click={() => onExportReport("json")}
            title={$t("{format} Raporu İndir", { format: "JSON" })}
          >
            JSON
          </button>
          <button
            type="button"
            class="rounded border border-zinc-200 px-1.5 py-0.5 text-[10px] font-semibold hover:bg-zinc-100 dark:border-zinc-700 dark:hover:bg-zinc-800"
            on:click={() => onExportReport("csv")}
            title={$t("{format} Raporu İndir", { format: "CSV" })}
          >
            CSV
          </button>
          <button
            type="button"
            class="rounded border border-zinc-200 px-1.5 py-0.5 text-[10px] font-semibold hover:bg-zinc-100 dark:border-zinc-700 dark:hover:bg-zinc-800"
            on:click={() => onExportReport("html")}
            title={$t("{format} Raporu İndir", { format: "HTML" })}
          >
            HTML
          </button>
        </div>
      {/if}
    </div>

    <!-- 3 Ayrık Katman Özet Kutuları -->
    <div class="grid grid-cols-3 gap-1.5 text-center text-[11px]">
      <div class="rounded-lg bg-zinc-50 p-1.5 dark:bg-zinc-800/70">
        <div class="text-sm font-bold text-indigo-600 dark:text-indigo-400">
          {filteredSummary.text_added_count + filteredSummary.text_deleted_count + filteredSummary.text_modified_count + filteredSummary.text_moved_count}
        </div>
        <div class="text-[10px] text-zinc-500">{$t("Metin Farkı")}</div>
        <div class="mt-0.5 text-[9px] text-zinc-400">
          +{filteredSummary.text_added_count} / -{filteredSummary.text_deleted_count} / ~{filteredSummary.text_modified_count}
        </div>
      </div>

      <div class="rounded-lg bg-zinc-50 p-1.5 dark:bg-zinc-800/70">
        <div class="text-sm font-bold text-violet-600 dark:text-violet-400">
          {filteredSummary.formatting_changes_count + filteredSummary.visual_changes_count + filteredSummary.image_graphic_changes_count + filteredSummary.background_changes_count}
        </div>
        <div class="text-[10px] text-zinc-500">{$t("Görsel & Biçim")}</div>
        <div class="mt-0.5 text-[9px] text-zinc-400">
          {$t("Biçim:{format} Görsel:{visual}", {
            format: filteredSummary.formatting_changes_count,
            visual: filteredSummary.image_graphic_changes_count + filteredSummary.visual_changes_count,
          })}
        </div>
      </div>

      <div class="rounded-lg bg-zinc-50 p-1.5 dark:bg-zinc-800/70">
        <div class="text-sm font-bold text-amber-600 dark:text-amber-400">
          {filteredSummary.pages_added_count + filteredSummary.pages_deleted_count + filteredSummary.pages_moved_count + filteredSummary.form_changes_count + filteredSummary.annotation_changes_count + filteredSummary.header_footer_changes_count}
        </div>
        <div class="text-[10px] text-zinc-500">{$t("Belge Yapısı")}</div>
        <div class="mt-0.5 text-[9px] text-zinc-400">
          {$t("Sayfa:{pages} Form/Not:{notes}", {
            pages: filteredSummary.pages_added_count + filteredSummary.pages_deleted_count + filteredSummary.pages_moved_count,
            notes: filteredSummary.form_changes_count + filteredSummary.annotation_changes_count,
          })}
        </div>
      </div>
    </div>

    {#if filteredSummary.changed_left_pages.length > 0 || filteredSummary.changed_right_pages.length > 0}
      <div class="mt-2 text-[10px] text-zinc-500 dark:text-zinc-400">
        <span>{$t("Değişiklik olan sayfalar:")}</span>
        {#if filteredSummary.changed_left_pages.length > 0}
          <span class="ml-1 font-medium">{$t("Sol [{pages}]", { pages: filteredSummary.changed_left_pages.join(", ") })}</span>
        {/if}
        {#if filteredSummary.changed_right_pages.length > 0}
          <span class="ml-1 font-medium">{$t("Sağ [{pages}]", { pages: filteredSummary.changed_right_pages.join(", ") })}</span>
        {/if}
      </div>
    {/if}

    <!-- Kategori Filtreleri -->
    <div class="mt-2.5 flex flex-wrap gap-1">
      {#each filterButtons as fb}
        <button
          type="button"
          class="rounded-md px-2 py-0.5 text-[10px] font-medium transition-colors
            {activeFilter === fb.id
              ? 'bg-indigo-600 text-white'
              : 'bg-zinc-100 text-zinc-600 hover:bg-zinc-200 dark:bg-zinc-800 dark:text-zinc-300'}"
          on:click={() => onSelectFilter(fb.id)}
        >
          {$t(fb.label)}
        </button>
      {/each}
    </div>

    <!-- Arama ve Önceki/Sonraki Navigasyon -->
    <div class="mt-2 flex items-center gap-1.5">
      <div class="relative flex-1">
        <Search size={12} class="absolute left-2 top-1/2 -translate-y-1/2 text-zinc-400" />
        <input
          type="text"
          placeholder={$t("Değişikliklerde ara…")}
          bind:value={searchQuery}
          on:input={onSearchInput}
          class="w-full rounded-lg border border-zinc-200 bg-zinc-50 py-1 pl-6 pr-2 text-xs dark:border-zinc-700 dark:bg-zinc-800"
        />
      </div>

      <button
        type="button"
        disabled={filteredChanges.length === 0}
        class="rounded-lg border border-zinc-200 p-1 hover:bg-zinc-100 disabled:opacity-30 dark:border-zinc-700 dark:hover:bg-zinc-800"
        on:click={() => onStepChange("first")}
        title={$t("İlk Değişikliğe Git")}
      >
        <ChevronsLeft size={14} />
      </button>
      <button
        type="button"
        disabled={filteredChanges.length === 0}
        class="rounded-lg border border-zinc-200 p-1 hover:bg-zinc-100 disabled:opacity-30 dark:border-zinc-700 dark:hover:bg-zinc-800"
        on:click={() => onStepChange("prev")}
        title={$t("Önceki Değişiklik")}
      >
        <ChevronLeft size={14} />
      </button>
      <span class="min-w-[38px] text-center font-mono text-[10px] text-zinc-500">
        {filteredChanges.length > 0 ? `${selectedChangeIndex + 1}/${filteredChanges.length}` : "0/0"}
      </span>
      <button
        type="button"
        disabled={filteredChanges.length === 0}
        class="rounded-lg border border-zinc-200 p-1 hover:bg-zinc-100 disabled:opacity-30 dark:border-zinc-700 dark:hover:bg-zinc-800"
        on:click={() => onStepChange("next")}
        title={$t("Sonraki Değişiklik")}
      >
        <ChevronRight size={14} />
      </button>
    </div>
  </div>

  <!-- Eşleştirme Belirsizlikleri ve Sınırlama Bildirimleri -->
  {#if comparisonResult && (comparisonResult.uncertainties.length > 0 || comparisonResult.limitations.length > 0)}
    <div class="max-h-28 space-y-1 overflow-y-auto border-b border-zinc-200 bg-amber-50/60 px-3 py-2 text-[11px] dark:border-zinc-800 dark:bg-amber-950/20">
      {#each comparisonResult.uncertainties as unc}
        <div class="flex items-start gap-1.5 text-amber-800 dark:text-amber-300">
          <AlertTriangle size={12} class="mt-0.5 shrink-0" />
          <span>{$t(unc)}</span>
        </div>
      {/each}
      {#each comparisonResult.limitations as lim}
        <div class="flex items-start gap-1.5 text-zinc-600 dark:text-zinc-400">
          <Info size={12} class="mt-0.5 shrink-0" />
          <span>{$t(lim)}</span>
        </div>
      {/each}
    </div>
  {/if}

  <!-- Değişiklik Listesi -->
  <div class="flex-1 overflow-y-auto p-2">
    {#if !comparisonResult}
      <div class="flex h-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-zinc-400">
        <Sparkles size={24} class="opacity-40" />
        <p>{$t("İki PDF seçip")} <strong>{$t("Karşılaştır")}</strong> {$t("butonuna bastığınızda tüm metin, biçim, görsel ve yapısal farklar burada listelenir.")}</p>
      </div>
    {:else if filteredChanges.length === 0}
      <div class="flex h-full flex-col items-center justify-center gap-2 p-4 text-center text-xs text-emerald-600 dark:text-emerald-400">
        <CheckCircle2 size={28} />
        <p class="font-semibold">{$t("Bu filtrede fark bulunmadı")}</p>
        <p class="text-zinc-400">{$t("Seçili kriterlere göre belgeler birbiriyle uyumlu görünüyor.")}</p>
      </div>
    {:else}
      <ul class="space-y-1.5">
        {#each filteredChanges as item, idx (item.id)}
          <li>
            <button
              type="button"
              on:click={() => onSelectChange(idx)}
              class="w-full rounded-xl border p-2.5 text-left transition-all
                {selectedChangeIndex === idx
                  ? 'border-indigo-500 bg-indigo-50/70 ring-1 ring-indigo-500 dark:border-indigo-500 dark:bg-indigo-950/40'
                  : 'border-zinc-200 bg-white hover:border-zinc-300 dark:border-zinc-800 dark:bg-zinc-900/60 dark:hover:border-zinc-700'}"
            >
              <div class="mb-1 flex items-center justify-between gap-1">
                <span
                  class="inline-block rounded-full px-2 py-0.5 text-[10px] font-semibold text-white"
                  style="background-color: {getChangeColor(item)}"
                >
                  {item.layer === "text" ? $t("Metin") : item.layer === "visual" ? $t("Görsel##layer") : $t("Yapısal")}
                </span>
                <span class="font-mono text-[10px] text-zinc-400">
                  {item.left_page ? $t("Sol S.{page}", { page: item.left_page }) : ""}
                  {item.left_page && item.right_page ? " ↔ " : ""}
                  {item.right_page ? $t("Sağ S.{page}", { page: item.right_page }) : ""}
                </span>
              </div>
              <p class="text-xs font-semibold text-zinc-800 dark:text-zinc-100">{$t(item.title)}</p>
              <p class="mt-0.5 text-[11px] text-zinc-500 dark:text-zinc-400">{$t(item.detail)}</p>
              {#if item.before_text || item.after_text}
                <div class="mt-1.5 space-y-0.5 rounded-lg bg-zinc-100/80 p-1.5 font-mono text-[10px] dark:bg-zinc-800/80">
                  {#if item.before_text}
                    <div class="truncate text-rose-600 dark:text-rose-400" title={item.before_text}>− {item.before_text}</div>
                  {/if}
                  {#if item.after_text}
                    <div class="truncate text-emerald-600 dark:text-emerald-400" title={item.after_text}>+ {item.after_text}</div>
                  {/if}
                </div>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</aside>
