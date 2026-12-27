<script lang="ts">
  import { getVersion } from "@tauri-apps/api/app";
  import { onMount, onDestroy, type Component } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { currentView, theme, pendingFiles, isCommandPaletteOpen, type ViewId } from "./lib/stores";
  import { openPdfDocument, hasAnyUnsavedChanges } from "./lib/docStore";
  import { locale, msg, t, type Locale } from "./lib/i18n";
  import ConfirmModal from "./lib/components/ConfirmModal.svelte";
  import PasswordModal from "./lib/components/PasswordModal.svelte";
  import CommandPalette from "./lib/components/CommandPalette.svelte";
  import {
    LayoutGrid, FilePlus2, Scissors, RotateCw, Layers, FileArchive,
    Image, Lock, Stamp, Sun, Moon, PenLine, History, Info, GitCompare, Zap, ScanText,
  } from "@lucide/svelte";
  import Toast from "./lib/components/Toast.svelte";
  import Dashboard from "./lib/views/Dashboard.svelte";
  import EditorView from "./lib/views/EditorView.svelte";
  import MergeView from "./lib/views/MergeView.svelte";
  import SplitView from "./lib/views/SplitView.svelte";
  import RotateView from "./lib/views/RotateView.svelte";
  import OrganizeView from "./lib/views/OrganizeView.svelte";
  import CompressView from "./lib/views/CompressView.svelte";
  import ImagesView from "./lib/views/ImagesView.svelte";
  import OcrView from "./lib/views/OcrView.svelte";
  import SecurityView from "./lib/views/SecurityView.svelte";
  import AnnotateView from "./lib/views/AnnotateView.svelte";
  import CompareView from "./lib/views/CompareView.svelte";
  import ActivityView from "./lib/views/ActivityView.svelte";

  let showExitModal = false;
  let unlistenDrop: (() => void) | undefined;
  let unlistenClose: (() => void) | undefined;
  let unlistenSingleInstance: (() => void) | undefined;
  let hoveredDropView: ViewId | null = null;

  function cleanPath(raw: unknown): string | null {
    if (typeof raw !== "string") return null;
    let p = raw.trim();
    if ((p.startsWith('"') && p.endsWith('"')) || (p.startsWith("'") && p.endsWith("'"))) {
      p = p.slice(1, -1).trim();
    }
    if (p.startsWith("file:///")) {
      p = decodeURIComponent(p.replace(/^file:\/\/\//, ""));
    } else if (p.startsWith("file://")) {
      p = decodeURIComponent(p.replace(/^file:\/\//, ""));
    }
    if (p.toLowerCase().endsWith(".pdf")) {
      return p;
    }
    return null;
  }

  async function openIncomingFiles(rawArgs: string[]) {
    const pdfs = (rawArgs || [])
      .map(cleanPath)
      .filter((p): p is string => Boolean(p));

    if (pdfs.length === 0) return;

    // Switch to editor view immediately so the user sees the editor without delay
    currentView.set("editor");

    for (const pdf of pdfs) {
      try {
        await openPdfDocument(pdf);
      } catch (err) {
        console.error("Failed to open incoming PDF:", pdf, err);
      }
    }
  }

  onMount(async () => {
    // 1. Single instance listener (files opened externally while running)
    try {
      unlistenSingleInstance = await listen<string[]>("open-files", async (event) => {
        await openIncomingFiles(event.payload || []);
      });
    } catch (e) {
      console.warn("Single-instance listener failed:", e);
    }

    // 2. Initial launch arguments (files opened on startup)
    try {
      const initialArgs = await invoke<string[]>("get_cli_args");
      await openIncomingFiles(initialArgs || []);
    } catch (e) {
      console.warn("Initial CLI args fetch failed:", e);
    }

    try {
      unlistenDrop = await getCurrentWebview().onDragDropEvent(async (event) => {
        if (event.payload.type === "over") {
          const dpr = window.devicePixelRatio || 1;
          const lx = event.payload.position.x / dpr;
          const ly = event.payload.position.y / dpr;
          const el = document.elementFromPoint(lx, ly);
          const btn = el?.closest("[data-view]");
          hoveredDropView = (btn?.getAttribute("data-view") as ViewId | null) ?? null;
        } else if (event.payload.type === "leave") {
          hoveredDropView = null;
        } else if (event.payload.type === "drop") {
          const dpr = window.devicePixelRatio || 1;
          const lx = event.payload.position.x / dpr;
          const ly = event.payload.position.y / dpr;
          const el = document.elementFromPoint(lx, ly);
          const btn = el?.closest("[data-view]");
          const target = (btn?.getAttribute("data-view") as ViewId | null) ?? hoveredDropView;
          hoveredDropView = null;

          const paths = event.payload.paths;
          if (!paths || paths.length === 0) return;

          let destinationView: ViewId;
          if (target) {
            destinationView = target;
          } else {
            let active: ViewId = "dashboard";
            currentView.subscribe((v) => (active = v))();
            destinationView = active === "dashboard" ? "editor" : active;
          }

          if (destinationView === "editor") {
            await openIncomingFiles(paths);
          } else {
            currentView.set(destinationView);
            pendingFiles.set({ targetView: destinationView, paths });
          }
        }
      });
    } catch (e) {
      console.warn("Global drag-drop listener failed:", e);
    }

    try {
      unlistenClose = await getCurrentWindow().onCloseRequested(async (event) => {
        if (hasAnyUnsavedChanges()) {
          event.preventDefault();
          showExitModal = true;
        }
      });
    } catch (e) {
      console.warn("Close guard listener failed:", e);
    }
  });

  onDestroy(() => {
    unlistenDrop?.();
    unlistenClose?.();
    unlistenSingleInstance?.();
  });

  async function forceExitApp() {
    showExitModal = false;
    try {
      if (unlistenClose) {
        unlistenClose();
        unlistenClose = undefined;
      }
      await invoke("exit_app");
    } catch {
      try {
        await getCurrentWindow().destroy();
      } catch {
        window.close();
      }
    }
  }

  /** Keys that open the webview's own search bar, print dialog or caret browsing. */
  function isBrowserShortcut(e: KeyboardEvent): boolean {
    if (e.key === "F3" || e.key === "F7") return true;
    return (e.ctrlKey || e.metaKey) && ["f", "g", "p"].includes(e.key.toLowerCase());
  }

  function handleGlobalKeyDown(e: KeyboardEvent) {
    // The page sees the key anyway: the editor has its own search and print.
    if (isBrowserShortcut(e)) e.preventDefault();

    if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && (e.key === "r" || e.key === "R"))) {
      e.preventDefault();
      return;
    }

    if ((e.ctrlKey || e.metaKey) && (e.key === "k" || e.key === "K")) {
      e.preventDefault();
      isCommandPaletteOpen.update((v) => !v);
      return;
    }

    if ((e.ctrlKey || e.metaKey) && (e.key === "q" || e.key === "Q")) {
      e.preventDefault();
      if (hasAnyUnsavedChanges()) {
        showExitModal = true;
      } else {
        forceExitApp();
      }
    }
  }

  const views: Record<Exclude<ViewId, "dashboard">, Component<any>> = {
    editor: EditorView,
    merge: MergeView,
    split: SplitView,
    rotate: RotateView,
    organize: OrganizeView,
    compress: CompressView,
    images: ImagesView,
    ocr: OcrView,
    security: SecurityView,
    annotate: AnnotateView,
    compare: CompareView,
    activity: ActivityView,
  };

  const nav: { group: string; items: { id: ViewId; label: string; icon: typeof FilePlus2 }[] }[] = [
    {
      group: msg("Editör"),
      items: [
        { id: "editor", label: msg("PDF Düzenle"), icon: PenLine },
        { id: "compare", label: msg("PDF Karşılaştır"), icon: GitCompare },
      ],
    },
    {
      group: msg("Temel"),
      items: [
        { id: "merge", label: msg("Birleştir"), icon: FilePlus2 },
        { id: "split", label: msg("Ayır"), icon: Scissors },
        { id: "organize", label: msg("Organize Et"), icon: RotateCw },
        { id: "compress", label: msg("Sıkıştır"), icon: FileArchive },
        { id: "images", label: msg("Dönüştür"), icon: Image },
        { id: "ocr", label: msg("Metin Tanıma (OCR)"), icon: ScanText },
        { id: "activity", label: msg("Son Değişiklikler"), icon: History },
      ],
    },
    {
      group: msg("Gelişmiş"),
      items: [
        { id: "security", label: msg("Şifrele"), icon: Lock },
        { id: "annotate", label: msg("Filigran & Numara"), icon: Stamp },
      ],
    },
  ];

  const languages: { id: Locale; name: string }[] = [
    { id: "tr", name: "Türkçe" }, // i18n-ignore
    { id: "en", name: "English" },
  ];

  let appVersion = "";
  getVersion().then((version) => (appVersion = version)).catch(() => {});
</script>

<svelte:window on:keydown|capture={handleGlobalKeyDown} />

<div class="flex h-full bg-zinc-100 text-zinc-900 dark:bg-zinc-950 dark:text-zinc-100">
  <nav class="relative z-20 flex w-56 shrink-0 flex-col border-r border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900">
    <button
      class="group flex items-center gap-2.5 px-4 py-4 text-left select-none transition-colors"
      on:click={() => currentView.set("dashboard")}
      title={$t("Ana Ekrana Dön")}
    >
      <img
        src={$theme === "dark" ? "/brand-logo-dark.png" : "/brand-logo.png"}
        alt="PDFkit"
        class="h-7 w-7 shrink-0 object-contain drop-shadow-sm transition-transform duration-200 group-hover:scale-105 dark:drop-shadow-[0_0_8px_rgba(167,139,250,0.35)]"
      />
      <div class="flex items-center font-brand tracking-tight leading-none select-none">
        <span class="text-[22px] text-zinc-900 dark:text-white">PDF</span>
        <span class="text-[22px] bg-gradient-to-r from-violet-600 via-indigo-600 to-purple-600 bg-clip-text text-transparent dark:from-violet-400 dark:via-indigo-400 dark:to-purple-300">kit</span>
      </div>
    </button>

    <div class="px-3 pb-2">
      <button
        type="button"
        on:click={() => isCommandPaletteOpen.set(true)}
        class="flex w-full items-center justify-between gap-2 rounded-xl border border-zinc-200/90 bg-zinc-50/90 px-2.5 py-1.5 text-xs text-zinc-500 shadow-2xs transition-all hover:border-indigo-400 hover:bg-white hover:text-indigo-600 dark:border-zinc-800 dark:bg-zinc-950/60 dark:text-zinc-400 dark:hover:border-indigo-500/70 dark:hover:bg-zinc-800 dark:hover:text-indigo-300"
        title={$t("Hızlı İşlem & Araç Başlatıcıyı Aç (Ctrl+K)")}
      >
        <span class="flex items-center gap-1.5 font-medium truncate">
          <Zap size={13} class="text-indigo-500 shrink-0" />
          <span>{$t("Hızlı İşlem")}</span>
        </span>
        <kbd class="rounded border border-zinc-300 bg-white px-1.5 py-0.5 text-[10px] font-semibold text-zinc-500 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-400">
          Ctrl+K
        </kbd>
      </button>
    </div>

    <div class="flex-1 overflow-y-auto px-3 pb-3">
      {#each nav as section}
        <p class="mb-1 mt-4 px-2 text-[11px] font-semibold uppercase tracking-wider text-zinc-400 dark:text-zinc-500">
          {$t(section.group)}
        </p>
        {#each section.items as item}
          <button
            data-view={item.id}
            class="mb-0.5 flex w-full items-center gap-2 rounded-lg px-3 py-2 text-sm transition-all
              {hoveredDropView === item.id
                ? 'bg-indigo-500/25 text-indigo-600 ring-2 ring-indigo-500 scale-[1.02] shadow-sm'
                : $currentView === item.id
                ? 'bg-indigo-600 text-white'
                : 'text-zinc-600 hover:bg-zinc-100 dark:text-zinc-300 dark:hover:bg-zinc-800'}"
            on:click={() => currentView.set(item.id)}
          >
            <svelte:component this={item.icon} size={15} class="shrink-0" />
            <span class="truncate">{$t(item.label)}</span>
          </button>
        {/each}
      {/each}
    </div>

    <div class="m-3 flex items-center gap-1.5">
      <button
        class="flex h-[30px] min-w-0 flex-1 items-center gap-1.5 whitespace-nowrap rounded-lg border border-zinc-200 px-2 text-xs text-zinc-500 hover:bg-zinc-100 dark:border-zinc-700 dark:text-zinc-400 dark:hover:bg-zinc-800 transition-colors"
        on:click={theme.toggle}
      >
        {#if $theme === "dark"}<Sun size={14} class="shrink-0" /> {$t("Açık Mod")}{:else}<Moon size={14} class="shrink-0" /> {$t("Koyu Mod")}{/if}
      </button>

      <div
        role="group"
        aria-label={$t("Uygulama dili")}
        class="flex shrink-0 rounded-lg border border-zinc-200 p-0.5 dark:border-zinc-700"
      >
        {#each languages as language}
          <button
            type="button"
            lang={language.id}
            title={language.name}
            aria-pressed={$locale === language.id}
            class="rounded-md px-1.5 py-1.5 text-[11px] font-semibold leading-none transition-colors
              {$locale === language.id
                ? 'bg-indigo-600 text-white'
                : 'text-zinc-500 hover:bg-zinc-100 dark:text-zinc-400 dark:hover:bg-zinc-800'}"
            on:click={() => locale.set(language.id)}
          >
            {language.id.toUpperCase()}
          </button>
        {/each}
      </div>

      <div class="relative group">
        <button
          type="button"
          class="flex h-7 w-7 items-center justify-center rounded-md text-zinc-400 hover:text-zinc-600 hover:bg-zinc-100 dark:text-zinc-500 dark:hover:text-zinc-300 dark:hover:bg-zinc-800 transition-colors"
          aria-label={$t("Telif Hakkı & Bilgi")}
        >
          <Info size={13} />
        </button>

        <div class="pointer-events-none absolute bottom-full left-1/2 -translate-x-1/2 mb-2 hidden w-max rounded-md bg-zinc-900 px-2.5 py-1.5 text-[11px] font-medium text-zinc-100 shadow-xl ring-1 ring-zinc-700/60 group-hover:flex items-center gap-1 z-50 dark:bg-zinc-800 dark:text-zinc-200">
          <span>Copyright (c) 2026 github.com/Chady1Dev</span>
          <div class="absolute -bottom-1 left-1/2 -translate-x-1/2 h-2 w-2 rotate-45 bg-zinc-900 dark:bg-zinc-800"></div>
        </div>
      </div>
    </div>

    {#if appVersion}
      <p class="-mt-1.5 mb-2 px-4 text-[10px] leading-none text-zinc-400 dark:text-zinc-600">
        {$t("Sürüm: {version}", { version: appVersion })}
      </p>
    {/if}
  </nav>

  <main class="flex min-w-0 flex-1 flex-col overflow-hidden {$currentView === 'editor' ? 'p-0' : $currentView === 'compare' ? 'overflow-hidden p-4' : 'overflow-y-auto p-6'}">
    {#if $currentView === "dashboard"}
      <Dashboard />
    {:else}
      <svelte:component this={views[$currentView]} />
    {/if}
  </main>
</div>

<Toast />
<PasswordModal />
<CommandPalette />

{#if showExitModal}
  <ConfirmModal
    title={$t("Uygulamadan Çıkmak İstiyor musunuz?")}
    message={$t("Açık belgelerinizde kaydedilmemiş düzenlemeler var. Kaydetmeden çıkarsanız bu değişiklikler kaybolacaktır.")}
    confirmLabel={$t("Kaydetmeden Çık")}
    cancelLabel={$t("Vazgeç")}
    onConfirm={forceExitApp}
    onCancel={() => (showExitModal = false)}
  />
{/if}
