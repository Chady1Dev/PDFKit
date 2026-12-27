<script lang="ts">
  import { Stamp } from "@lucide/svelte";
  import { t } from "../../i18n";

  export let isRemovingWatermark = false;
  export let onConfirm: () => void;
  export let onCancel: () => void;
</script>

<div class="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-xs p-4">
  <div class="w-full max-w-sm rounded-2xl bg-white p-6 shadow-2xl dark:bg-zinc-900 border border-zinc-200 dark:border-zinc-800 animate-in fade-in zoom-in-95 duration-150">
    <div class="flex items-center gap-3 mb-4">
      <div class="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-rose-50 text-rose-600 dark:bg-rose-950/60 dark:text-rose-400">
        <Stamp size={20} />
      </div>
      <div>
        <h3 class="text-base font-bold text-zinc-900 dark:text-zinc-100">{$t("Filigranı Kaldır")}</h3>
        <p class="text-xs text-zinc-500 dark:text-zinc-400">{$t("Belgedeki tüm filigranları ve damgaları temizler.")}</p>
      </div>
    </div>

    <p class="mb-6 text-xs text-zinc-600 dark:text-zinc-300 leading-relaxed">
      {$t("Bu işlem belgedeki tüm çapraz filigranları, damgaları ve şeffaf işaretleri otomatik olarak temizler. Devam etmek istiyor musunuz?")}
    </p>

    <div class="flex items-center justify-end gap-2.5">
      <button
        type="button"
        class="rounded-xl border border-zinc-300 px-4 py-2 text-xs font-semibold text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:text-zinc-300 dark:hover:bg-zinc-800 transition-colors"
        disabled={isRemovingWatermark}
        on:click={onCancel}
      >
        {$t("Vazgeç")}
      </button>
      <button
        type="button"
        class="flex items-center gap-1.5 rounded-xl bg-rose-600 px-4 py-2 text-xs font-bold text-white shadow-md shadow-rose-600/25 hover:bg-rose-500 disabled:opacity-50 transition-all active:scale-95"
        disabled={isRemovingWatermark}
        on:click={onConfirm}
      >
        <Stamp size={14} />
        {isRemovingWatermark ? $t("Temizleniyor...") : $t("Filigranı Kaldır")}
      </button>
    </div>
  </div>
</div>
