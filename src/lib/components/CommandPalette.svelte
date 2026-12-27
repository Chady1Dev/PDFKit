<script lang="ts">
  import { tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import {
    Zap,
    Search,
    PenLine,
    GitCompare,
    FilePlus2,
    Scissors,
    RotateCw,
    FileArchive,
    Image,
    Lock,
    Stamp,
    History,
    Sun,
    Moon,
    FolderOpen,
    LayoutGrid,
    FileText,
    CornerDownLeft,
    ArrowUpDown,
    X,
    ScanText,
    Languages,
  } from "@lucide/svelte";
  import {
    currentView,
    theme,
    isCommandPaletteOpen,
    pendingPageJump,
    pendingOpenSearch,
    type ViewId,
  } from "../stores";
  import { openDocs, activeDocId, openPdfDocument } from "../docStore";
  import { recentFiles } from "../recentFiles";
  import { locale, msg, t, tr } from "../i18n";
  import { en } from "../i18n/en";

  /** Group headings in display order. */
  const groupOrder = [msg("Sayfa Atlama"), msg("Hızlı Eylemler"), msg("PDF Araçları"), msg("Son Açılan Belgeler")] as const;

  interface PaletteEntry {
    id: string;
    group: (typeof groupOrder)[number];
    title: string;
    subtitle: string;
    keywords: string;
    icon: typeof PenLine;
    badge?: string;
    run: () => void | Promise<void>;
  }

  let query = "";
  let selectedIndex = 0;
  let searchInputEl: HTMLInputElement | null = null;
  let listContainerEl: HTMLDivElement | null = null;

  $: activeDoc = $openDocs.find((d) => d.id === $activeDocId) ?? null;

  $: if ($isCommandPaletteOpen) {
    query = "";
    selectedIndex = 0;
    tick().then(() => {
      searchInputEl?.focus();
    });
  }

  const plainLetters: Record<string, string> = { İ: "i", I: "i", ı: "i", Ş: "s", ş: "s", Ğ: "g", ğ: "g", Ü: "u", ü: "u", Ö: "o", ö: "o", Ç: "c", ç: "c" }; // i18n-ignore

  function normTr(s: string): string {
    return s.replace(/[İIıŞşĞğÜüÖöÇç]/g, (letter) => plainLetters[letter]).toLowerCase(); // i18n-ignore
  }

  function closePalette() {
    isCommandPaletteOpen.set(false);
  }

  async function openNewPdfFromPalette() {
    closePalette();
    const selected = await open({
      multiple: false,
      filters: [{ name: tr("PDF Belgeleri"), extensions: ["pdf"] }],
    });
    if (typeof selected === "string" && selected) {
      const id = await openPdfDocument(selected);
      if (id) currentView.set("editor");
    }
  }

  function jumpToDocPage(page: number) {
    closePalette();
    currentView.set("editor");
    pendingPageJump.set(page);
  }

  function openDocumentSearch() {
    closePalette();
    currentView.set("editor");
    pendingOpenSearch.set(true);
  }

  const toolItems: {
    id: ViewId;
    title: string;
    subtitle: string;
    keywords: string;
    icon: typeof PenLine;
  }[] = [
    {
      id: "editor",
      title: msg("PDF Düzenle"),
      subtitle: msg("Metin, çizim, vurgu, kalıcı sansür, form doldurma ve E-İmza inceleme"),
      keywords: "editor duzenle kalem imza sansur silgi form oku",
      icon: PenLine,
    },
    {
      id: "compare",
      title: msg("PDF Karşılaştır"),
      subtitle: msg("İki PDF arasındaki metin, biçim ve görsel farkları yan yana gör"),
      keywords: "karsilastir compare diff fark heatmap overlay",
      icon: GitCompare,
    },
    {
      id: "merge",
      title: msg("PDF Birleştir"),
      subtitle: msg("Birden çok PDF dosyasını tek bir belgede topla"),
      keywords: "birlestir merge ekle topla",
      icon: FilePlus2,
    },
    {
      id: "split",
      title: msg("PDF Ayır / Böl"),
      subtitle: msg("Sayfa aralıklarına göre belgeyi ayrı parçalara böl"),
      keywords: "ayir bol split parcala",
      icon: Scissors,
    },
    {
      id: "organize",
      title: msg("Sayfaları Organize Et"),
      subtitle: msg("Sayfaları döndür, sürükle-bırak ile sırala ve sil"),
      keywords: "organize sirala dondur rotate sil sayfa",
      icon: RotateCw,
    },
    {
      id: "compress",
      title: msg("PDF Sıkıştır"),
      subtitle: msg("Dosya boyutunu kaliteyi koruyarak küçült"),
      keywords: "sikistir compress boyut kucult mb",
      icon: FileArchive,
    },
    {
      id: "images",
      title: msg("Dönüştür (Word, Excel, PPT, Görsel)"),
      subtitle: msg("PDF'i Office belgelerine veya görsellere çevir"),
      keywords: "donustur convert word docx excel xlsx ppt powerpoint txt resim gorsel",
      icon: Image,
    },
    {
      id: "ocr",
      title: msg("Metin Tanıma (OCR)"),
      subtitle: msg("Taranmış PDF'leri aranabilir yap, metni kopyala veya TXT olarak kaydet"),
      keywords: "ocr metin tanima taranmis tarama scan aranabilir searchable yazi oku",
      icon: ScanText,
    },
    {
      id: "security",
      title: msg("Şifrele, E-İmza & İz Temizle"),
      subtitle: msg("AES-256 şifre, şifre kaldırma, PAdES imza ve gizli metadata temizleme"),
      keywords: "sifrele kilit guvenlik parola metadata sanitize iz temizle e-imza pades",
      icon: Lock,
    },
    {
      id: "annotate",
      title: msg("Filigran & Sayfa Numarası"),
      subtitle: msg("Belgeye filigran ekle/kaldır ve sayfa numarası bas"),
      keywords: "filigran watermark numara sayfa damga",
      icon: Stamp,
    },
    {
      id: "activity",
      title: msg("Son Değişiklikler"),
      subtitle: msg("Cihazdaki yerel PDF işlem geçmişi"),
      keywords: "gecmis activity log son islemler",
      icon: History,
    },
  ];

  $: parsedPageJump = (() => {
    if (!activeDoc) return null;
    const trimmed = query.trim();
    const match = trimmed.match(/^(?:sayfa\s*|s\.?\s*|page\s*)?(\d+)$/i);
    if (!match) return null;
    const num = parseInt(match[1], 10);
    if (!Number.isFinite(num) || num < 1 || num > activeDoc.pageCount) return null;
    return num;
  })();

  $: allEntries = (() => {
    const entries: PaletteEntry[] = [];

    if (parsedPageJump !== null && activeDoc) {
      entries.push({
        id: `jump-${parsedPageJump}`,
        group: msg("Sayfa Atlama"),
        title: $t("{page}. Sayfaya Atla", { page: parsedPageJump }),
        subtitle: $t("Açık belge: {name} (Toplam {n} sayfa)", { name: activeDoc.name, n: activeDoc.pageCount }),
        keywords: `sayfa ${parsedPageJump} atla git`,
        icon: FileText,
        badge: $t("Sayfa Git"),
        run: () => jumpToDocPage(parsedPageJump!),
      });
    }

    entries.push(
      {
        id: "action-open-file",
        group: msg("Hızlı Eylemler"),
        title: $t("Yeni PDF Dosyası Aç..."),
        subtitle: $t("Bilgisayardan bir PDF seçip Editör'de görüntüle"),
        keywords: "ac dosya sec yeni pdf open file new",
        icon: FolderOpen,
        badge: $t("Eylem"),
        run: openNewPdfFromPalette,
      },
      {
        id: "action-toggle-theme",
        group: msg("Hızlı Eylemler"),
        title: $theme === "dark" ? $t("Açık Mod'a Geç") : $t("Koyu Mod'a Geç"),
        subtitle: $t("Uygulama görünüm temasını değiştir"),
        keywords: "tema koyu acik dark light mod theme mode",
        icon: $theme === "dark" ? Sun : Moon,
        badge: $t("Tema"),
        run: () => {
          theme.toggle();
          closePalette();
        },
      },
      {
        id: "action-toggle-language",
        group: msg("Hızlı Eylemler"),
        title: $t("Dil: Türkçe / English"),
        subtitle: $locale === "tr" ? $t("Uygulama dilini İngilizce yap") : $t("Uygulama dilini Türkçe yap"),
        keywords: "dil turkce ingilizce language turkish english lang",
        icon: Languages,
        badge: $t("Dil"),
        run: () => {
          locale.set($locale === "tr" ? "en" : "tr");
          closePalette();
        },
      },
      {
        id: "action-dashboard",
        group: msg("Hızlı Eylemler"),
        title: $t("Ana Ekrana Dön"),
        subtitle: $t("Tüm araçların ve son dosyaların bulunduğu başlangıç ekranı"),
        keywords: "ana ekran dashboard baslangic ev home start",
        icon: LayoutGrid,
        badge: $t("Görünüm"),
        run: () => {
          currentView.set("dashboard");
          closePalette();
        },
      },
    );

    if (activeDoc) {
      entries.push({
        id: "action-doc-search",
        group: msg("Hızlı Eylemler"),
        title: $t("Belge İçinde Metin / Kelime Ara"),
        subtitle: $t('"{name}" içinde kelime bulmak için belge aramasını açar', { name: activeDoc.name }),
        keywords: "bul ara kelime metin belge search find word text document ctrl+f",
        icon: Search,
        badge: "Ctrl+F",
        run: openDocumentSearch,
      });
    }

    for (const tool of toolItems) {
      entries.push({
        id: `tool-${tool.id}`,
        group: msg("PDF Araçları"),
        title: $t(tool.title),
        subtitle: $t(tool.subtitle),
        // Turkish and English texts, so both find the tool in either language.
        keywords: `${tool.title} ${tool.subtitle} ${en[tool.title]} ${en[tool.subtitle]} ${tool.keywords}`,
        icon: tool.icon,
        badge: $currentView === tool.id ? $t("Açık") : undefined,
        run: () => {
          currentView.set(tool.id);
          closePalette();
        },
      });
    }

    for (const rf of $recentFiles.slice(0, 5)) {
      entries.push({
        id: `recent-${rf.path}`,
        group: msg("Son Açılan Belgeler"),
        title: rf.name,
        subtitle: rf.pageCount ? $t("{n} sayfa · Son açılan belge", { n: rf.pageCount }) : rf.path,
        keywords: `${rf.name} son dosya ac recent file open`,
        icon: FileText,
        badge: $t("Aç"),
        run: async () => {
          closePalette();
          const id = await openPdfDocument(rf.path);
          if (id) currentView.set("editor");
        },
      });
    }

    return entries;
  })();

  $: filteredEntries = (() => {
    const q = normTr(query.trim());
    if (!q) {
      // Without query, keep clean prioritization: Page Jump -> Quick Actions -> Tools -> Recents
      return allEntries;
    }
    const tokens = q.split(/\s+/).filter(Boolean);
    return allEntries.filter((item) => {
      if (item.group === "Sayfa Atlama") return true;
      const hay = normTr(`${item.title} ${item.subtitle} ${item.keywords}`);
      return tokens.every((tok) => hay.includes(tok));
    });
  })();

  $: if (selectedIndex >= filteredEntries.length) {
    selectedIndex = Math.max(0, filteredEntries.length - 1);
  }

  $: groupedEntries = (() => {
    const groups: { group: PaletteEntry["group"]; items: { item: PaletteEntry; flatIdx: number }[] }[] = [];
    let flatIdx = 0;
    for (const g of groupOrder) {
      const matched = filteredEntries.filter((e) => e.group === g);
      if (matched.length > 0) {
        groups.push({
          group: g,
          items: matched.map((item) => ({ item, flatIdx: flatIdx++ })),
        });
      }
    }
    return groups;
  })();

  function scrollActiveIntoView(idx: number) {
    tick().then(() => {
      const btn = listContainerEl?.querySelector(`[data-palette-idx="${idx}"]`);
      if (btn instanceof HTMLElement) {
        btn.scrollIntoView({ block: "nearest" });
      }
    });
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (!$isCommandPaletteOpen) return;

    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      closePalette();
      return;
    }
    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (filteredEntries.length > 0) {
        selectedIndex = (selectedIndex + 1) % filteredEntries.length;
        scrollActiveIntoView(selectedIndex);
      }
      return;
    }
    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (filteredEntries.length > 0) {
        selectedIndex = (selectedIndex - 1 + filteredEntries.length) % filteredEntries.length;
        scrollActiveIntoView(selectedIndex);
      }
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      const target = filteredEntries[selectedIndex];
      if (target) {
        target.run();
      }
    }
  }
</script>

<svelte:window on:keydown={handleKeyDown} />

{#if $isCommandPaletteOpen}
  <!-- svelte-ignore a11y-click-events-have-key-events a11y-no-static-element-interactions -->
  <div
    class="fixed inset-0 z-[110] flex items-start justify-center bg-black/50 backdrop-blur-xs pt-[11vh] px-4"
    on:click|self={closePalette}
  >
    <div
      class="flex w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-zinc-200 bg-white shadow-2xl dark:border-zinc-800 dark:bg-zinc-900 animate-in fade-in zoom-in-95 duration-150"
    >
      <!-- Dostane Başlık Bandı: Ctrl+F ile Farkı Netleştirir -->
      <div class="flex items-center justify-between gap-3 border-b border-zinc-100 bg-gradient-to-r from-indigo-50/90 via-violet-50/70 to-white px-4 py-2.5 dark:border-zinc-800 dark:from-indigo-950/50 dark:via-violet-950/30 dark:to-zinc-900">
        <div class="flex items-center gap-2.5 min-w-0">
          <div class="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-indigo-600 text-white shadow-xs">
            <Zap size={14} />
          </div>
          <div class="min-w-0">
            <p class="text-xs font-bold text-zinc-900 dark:text-zinc-100">
              {$t("Hızlı İşlem & Araç Başlatıcı")}
            </p>
            <p class="truncate text-[11px] text-zinc-500 dark:text-zinc-400">
              {$t("Araçlar arasında gezinin, tema değiştirin veya sayfaya atlayın")}
            </p>
          </div>
        </div>

        <button
          type="button"
          class="rounded-lg p-1 text-zinc-400 hover:bg-zinc-200/60 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
          on:click={closePalette}
          title={$t("Kapat (Esc)")}
        >
          <X size={15} />
        </button>
      </div>

      <!-- Arama Input -->
      <div class="relative flex items-center border-b border-zinc-200 px-4 py-3 dark:border-zinc-800">
        <Search size={18} class="shrink-0 text-indigo-500" />
        <input
          bind:this={searchInputEl}
          type="text"
          bind:value={query}
          on:input={() => (selectedIndex = 0)}
          placeholder={activeDoc
            ? $t('Ne yapmak istiyorsunuz? Örn: "filigran", "şifrele", veya sayfa numarası (1-{count})', { count: activeDoc.pageCount })
            : $t('Ne yapmak istiyorsunuz? Örn: "birleştir", "filigran", "word", "tema"...')}
          class="w-full bg-transparent px-3 text-sm text-zinc-900 placeholder-zinc-400 focus:outline-none dark:text-zinc-100 dark:placeholder-zinc-500"
        />
        {#if query}
          <button
            type="button"
            class="rounded-md px-1.5 py-0.5 text-[11px] font-medium text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-800"
            on:click={() => {
              query = "";
              selectedIndex = 0;
              searchInputEl?.focus();
            }}
          >
            {$t("Temizle")}
          </button>
        {/if}
      </div>

      <!-- Sonuç Listesi -->
      <div bind:this={listContainerEl} class="max-h-[52vh] overflow-y-auto p-2 space-y-3">
        {#if filteredEntries.length === 0}
          <div class="py-10 text-center text-xs text-zinc-400">
            <p class="font-medium text-zinc-500 dark:text-zinc-300">
              {$t('"{query}" için eşleşen araç veya eylem bulunamadı.', { query })}
            </p>
            {#if activeDoc}
              <button
                type="button"
                class="mt-3 inline-flex items-center gap-1.5 rounded-lg bg-indigo-50 px-3 py-1.5 font-semibold text-indigo-700 hover:bg-indigo-100 dark:bg-indigo-950/60 dark:text-indigo-300"
                on:click={openDocumentSearch}
              >
                <Search size={13} /> {$t('Belge içinde "{query}" metnini mi aramak istediniz? (Ctrl+F)', { query })}
              </button>
            {/if}
          </div>
        {:else}
          {#each groupedEntries as grp}
            <div>
              <p class="mb-1 px-2.5 text-[10px] font-bold uppercase tracking-wider text-zinc-400 dark:text-zinc-500">
                {$t(grp.group)}
              </p>
              <div class="space-y-0.5">
                {#each grp.items as { item, flatIdx } (item.id)}
                  <button
                    type="button"
                    data-palette-idx={flatIdx}
                    on:mouseenter={() => (selectedIndex = flatIdx)}
                    on:click={() => item.run()}
                    class="flex w-full items-center justify-between gap-3 rounded-xl px-3 py-2 text-left transition-all
                      {selectedIndex === flatIdx
                        ? 'bg-indigo-600 text-white shadow-sm'
                        : 'text-zinc-700 hover:bg-zinc-100 dark:text-zinc-200 dark:hover:bg-zinc-800/80'}"
                  >
                    <div class="flex items-center gap-3 min-w-0">
                      <div
                        class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg transition-colors
                          {selectedIndex === flatIdx
                            ? 'bg-white/20 text-white'
                            : 'bg-zinc-100 text-zinc-600 dark:bg-zinc-800 dark:text-zinc-300'}"
                      >
                        <svelte:component this={item.icon} size={16} />
                      </div>
                      <div class="min-w-0">
                        <p class="truncate text-xs font-semibold">{item.title}</p>
                        <p
                          class="truncate text-[11px]
                            {selectedIndex === flatIdx ? 'text-indigo-100' : 'text-zinc-400 dark:text-zinc-500'}"
                        >
                          {item.subtitle}
                        </p>
                      </div>
                    </div>

                    {#if item.badge}
                      <span
                        class="shrink-0 rounded-md px-2 py-0.5 text-[10px] font-semibold
                          {selectedIndex === flatIdx
                            ? 'bg-white/20 text-white'
                            : 'bg-zinc-100 text-zinc-500 dark:bg-zinc-800 dark:text-zinc-400'}"
                      >
                        {item.badge}
                      </span>
                    {/if}
                  </button>
                {/each}
              </div>
            </div>
          {/each}
        {/if}
      </div>

      <!-- Alt Bilgilendirme Çubuğu (Ctrl+F ile Fark Vurgusu) -->
      <div class="flex flex-wrap items-center justify-between gap-2 border-t border-zinc-100 bg-zinc-50/80 px-4 py-2 text-[11px] text-zinc-500 dark:border-zinc-800 dark:bg-zinc-950/60 dark:text-zinc-400">
        <div class="flex items-center gap-3">
          <span class="inline-flex items-center gap-1">
            <ArrowUpDown size={11} /> {$t("Gezin")}
          </span>
          <span class="inline-flex items-center gap-1">
            <CornerDownLeft size={11} /> {$t("Seç / Aç")}
          </span>
        </div>

        {#if activeDoc}
          <button
            type="button"
            class="inline-flex items-center gap-1 text-[11px] font-medium text-indigo-600 hover:underline dark:text-indigo-400"
            on:click={openDocumentSearch}
          >
            <Search size={11} /> {$t("Belge içinde kelime ara:")} <kbd class="rounded border border-zinc-300 px-1 py-0.5 text-[10px] dark:border-zinc-700">Ctrl+F</kbd>
          </button>
        {:else}
          <span>{$t("Belge içi kelime arama için Editör'de")} <kbd class="rounded border border-zinc-300 px-1 py-0.5 text-[10px] dark:border-zinc-700">Ctrl+F</kbd></span>
        {/if}
      </div>
    </div>
  </div>
{/if}
