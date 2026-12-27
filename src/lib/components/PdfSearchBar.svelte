<script lang="ts" context="module">
  export interface SearchMatch {
    page: number;
    text: string;
    x: number;
    y: number;
    width: number;
    height: number;
  }
</script>

<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { Search, ChevronUp, ChevronDown, X, CaseSensitive } from "@lucide/svelte";
  import type { OpenDocument } from "../docStore";
  import { t } from "../i18n";
  import type { TextItemData } from "../pdf";

  export let doc: OpenDocument;
  export let onJumpToPage: (page: number) => void;
  export let onHighlightMatch: (match: SearchMatch | null) => void;
  export let onClose: () => void;

  let query = "";
  let matchCase = false;
  let matches: SearchMatch[] = [];
  let currentIndex = -1;
  let searching = false;
  let searchDebounceTimer: any;
  let inputEl: HTMLInputElement;

  onMount(() => {
    tick().then(focus);
  });

  export function focus() {
    inputEl?.focus();
    inputEl?.select();
  }

  /**
   * Text to compare when case does not matter. All four Turkish i's count as one letter, so that
   * "istanbul" finds "İSTANBUL" and "ISTANBUL". Keeps the length, because positions are counted.
   */
  function foldCase(text: string): string {
    return Array.from({ length: text.length }, (_, i) => {
      const lower = "ıİI".includes(text[i]) ? "i" : text[i].toLowerCase(); // i18n-ignore
      return lower.length === 1 ? lower : text[i];
    }).join("");
  }

  /** Raised by every search; an older one that is still reading pages stops. */
  let searchRun = 0;

  onDestroy(() => {
    searchRun++;
    clearTimeout(searchDebounceTimer);
    onHighlightMatch(null);
  });

  /** `jump` is off when the document changed instead of the query: the page in view stays. */
  async function performSearch(jump = true) {
    clearTimeout(searchDebounceTimer);
    const run = ++searchRun;
    searchDebounceTimer = setTimeout(async () => {
      const q = matchCase ? query.trim() : foldCase(query.trim());
      if (!q || !doc) {
        matches = [];
        currentIndex = -1;
        searching = false;
        onHighlightMatch(null);
        return;
      }

      searching = true;
      const foundMatches: SearchMatch[] = [];

      try {
        for (let p = 1; p <= doc.pageCount; p++) {
          const items = await doc.handle.getPageTextItems(p);
          if (run !== searchRun) return;
          for (const item of items) {
            const itemText = matchCase ? item.str : foldCase(item.str);
            let startIdx = 0;
            while ((startIdx = itemText.indexOf(q, startIdx)) !== -1) {
              const charWidth = item.width / Math.max(1, item.str.length);
              foundMatches.push({
                page: p,
                text: item.str.substr(startIdx, q.length),
                x: item.x + startIdx * charWidth,
                y: item.y,
                width: Math.max(14, q.length * charWidth),
                height: item.height || 14,
              });
              startIdx += q.length;
            }
          }
        }

        matches = foundMatches;
        if (matches.length > 0) {
          // If current page has matches, focus the first one on or after current page
          const firstOnPage = matches.findIndex((m) => m.page >= doc.currentPage);
          currentIndex = firstOnPage !== -1 ? firstOnPage : 0;
          if (jump) jumpToCurrent();
          else onHighlightMatch(null);
        } else {
          currentIndex = -1;
          onHighlightMatch(null);
        }
      } catch (e) {
        console.warn("Search error:", e);
      } finally {
        if (run === searchRun) searching = false;
      }
    }, 150);
  }

  function jumpToCurrent() {
    if (currentIndex < 0 || currentIndex >= matches.length) return;
    const match = matches[currentIndex];
    if (doc.currentPage !== match.page) {
      onJumpToPage(match.page);
    }
    onHighlightMatch(match);
  }

  function nextMatch() {
    if (matches.length === 0) return;
    currentIndex = (currentIndex + 1) % matches.length;
    jumpToCurrent();
  }

  function prevMatch() {
    if (matches.length === 0) return;
    currentIndex = (currentIndex - 1 + matches.length) % matches.length;
    jumpToCurrent();
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      if (e.shiftKey) {
        prevMatch();
      } else {
        nextMatch();
      }
    } else if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  }

  $: if (query !== undefined || matchCase !== undefined) {
    performSearch();
  }

  let searchedHandle = doc.handle;
  $: if (doc.handle !== searchedHandle) {
    searchedHandle = doc.handle;
    performSearch(false);
  }
</script>

<!-- Sticky and without height: stays in the corner of the scrolling view and takes no room -->
<div class="sticky left-0 top-0 z-40 h-0 w-full">
<div class="absolute right-0 top-0 flex items-center gap-1.5 rounded-xl border border-zinc-200/80 bg-white/95 p-1.5 shadow-xl backdrop-blur-md dark:border-zinc-700/80 dark:bg-zinc-800/95 text-zinc-800 dark:text-zinc-200 animate-in fade-in slide-in-from-top-2 duration-150">
  <Search size={15} class="ml-1.5 text-zinc-400 shrink-0" />

  <input
    bind:this={inputEl}
    bind:value={query}
    on:keydown={handleKeydown}
    placeholder={$t("PDF içinde ara...")}
    class="w-44 bg-transparent px-1.5 py-0.5 text-xs font-medium outline-none placeholder:text-zinc-400"
  />

  <div class="flex items-center text-[11px] font-mono font-semibold text-zinc-500 px-1 shrink-0 min-w-[50px] justify-center">
    {#if searching}
      <span class="text-zinc-400 animate-pulse text-[10px]">{$t("Aranıyor...")}</span>
    {:else if query.trim() && matches.length === 0}
      <span class="text-rose-500 text-[10px]">{$t("0 sonuç")}</span>
    {:else if matches.length > 0}
      <span class="text-indigo-600 dark:text-indigo-400">{currentIndex + 1}/{matches.length}</span>
    {/if}
  </div>

  <div class="h-3.5 w-px bg-zinc-200 dark:bg-zinc-700"></div>

  <!-- Case sensitive toggle -->
  <button
    class="rounded p-1 transition-colors {matchCase ? 'bg-indigo-100 text-indigo-700 dark:bg-indigo-900/60 dark:text-indigo-300' : 'text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-700'}"
    title={matchCase ? $t("Büyük/küçük harf duyarlı: Açık") : $t("Büyük/küçük harf duyarlı: Kapalı")}
    on:click={() => { matchCase = !matchCase; }}
  >
    <CaseSensitive size={14} />
  </button>

  <!-- Prev match button -->
  <button
    class="rounded p-1 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800 disabled:opacity-30 dark:text-zinc-400 dark:hover:bg-zinc-700 transition-colors"
    title={$t("Önceki Eşleşme (Shift+Enter)")}
    disabled={matches.length === 0}
    on:click={prevMatch}
  >
    <ChevronUp size={14} />
  </button>

  <!-- Next match button -->
  <button
    class="rounded p-1 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-800 disabled:opacity-30 dark:text-zinc-400 dark:hover:bg-zinc-700 transition-colors"
    title={$t("Sonraki Eşleşme (Enter)")}
    disabled={matches.length === 0}
    on:click={nextMatch}
  >
    <ChevronDown size={14} />
  </button>

  <div class="h-3.5 w-px bg-zinc-200 dark:bg-zinc-700"></div>

  <!-- Close button -->
  <button
    class="rounded p-1 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-700 transition-colors"
    title={$t("Aramayı Kapat (Esc)")}
    on:click={onClose}
  >
    <X size={14} />
  </button>
</div>
</div>
