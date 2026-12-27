<script lang="ts">
  import { tick } from "svelte";
  import { Lock, Eye, EyeOff, Unlock, X } from "@lucide/svelte";
  import {
    passwordPrompt,
    submitPasswordPrompt,
    cancelPasswordPrompt,
  } from "../passwordPromptStore";
  import { t } from "../i18n";

  let password = "";
  let showPassword = false;
  let inputEl: HTMLInputElement | null = null;
  let lastPromptPath: string | null = null;

  $: if ($passwordPrompt && $passwordPrompt.path !== lastPromptPath) {
    lastPromptPath = $passwordPrompt.path;
    password = "";
    showPassword = false;
    tick().then(() => {
      inputEl?.focus();
    });
  } else if (!$passwordPrompt) {
    lastPromptPath = null;
  }

  // The box was disabled during the check and has lost the focus.
  $: if ($passwordPrompt?.error) {
    tick().then(() => {
      inputEl?.focus();
      inputEl?.select();
    });
  }

  function handleSubmit() {
    if (!$passwordPrompt || $passwordPrompt.busy) return;
    if (!password) return;
    submitPasswordPrompt(password);
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (!$passwordPrompt) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      cancelPasswordPrompt();
    }
  }
</script>

<svelte:window on:keydown={handleKeyDown} />

{#if $passwordPrompt}
  <div class="fixed inset-0 z-[100] flex items-center justify-center bg-black/60 backdrop-blur-xs p-4">
    <form
      on:submit|preventDefault={handleSubmit}
      class="w-full max-w-md rounded-2xl border border-zinc-200 bg-white p-6 shadow-2xl dark:border-zinc-800 dark:bg-zinc-900 animate-in fade-in zoom-in-95 duration-150"
    >
      <div class="flex items-start justify-between gap-3 mb-4">
        <div class="flex items-center gap-3 min-w-0">
          <div class="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl bg-amber-50 text-amber-600 dark:bg-amber-950/60 dark:text-amber-400">
            <Lock size={22} />
          </div>
          <div class="min-w-0">
            <h3 class="text-base font-bold text-zinc-900 dark:text-zinc-100">
              {$t("Şifreli PDF Belgesi")}
            </h3>
            <p
              class="truncate text-xs font-mono text-zinc-500 dark:text-zinc-400"
              title={$passwordPrompt.path}
            >
              {$passwordPrompt.fileName}
            </p>
          </div>
        </div>
        <button
          type="button"
          class="rounded-lg p-1 text-zinc-400 hover:bg-zinc-100 hover:text-zinc-700 dark:hover:bg-zinc-800 dark:hover:text-zinc-200"
          on:click={cancelPasswordPrompt}
          disabled={$passwordPrompt.busy}
          title={$t("Kapat (Esc)")}
        >
          <X size={16} />
        </button>
      </div>

      <p class="mb-4 text-xs leading-relaxed text-zinc-600 dark:text-zinc-300">
        {$t("Bu belge parola ile korunmaktadır. Kilidi yalnızca bellekte açıp doğrudan görüntülemek için belgenin parolasını girin.")}
      </p>

      <div class="relative mb-3">
        {#if showPassword}
          <input
            bind:this={inputEl}
            type="text"
            bind:value={password}
            placeholder={$t("PDF parolasını girin...")}
            disabled={$passwordPrompt.busy}
            class="w-full rounded-xl border border-zinc-300 bg-white py-2.5 pl-3.5 pr-10 text-sm text-zinc-900 focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/20 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
          />
        {:else}
          <input
            bind:this={inputEl}
            type="password"
            bind:value={password}
            placeholder={$t("PDF parolasını girin...")}
            disabled={$passwordPrompt.busy}
            class="w-full rounded-xl border border-zinc-300 bg-white py-2.5 pl-3.5 pr-10 text-sm text-zinc-900 focus:border-indigo-500 focus:outline-none focus:ring-2 focus:ring-indigo-500/20 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
          />
        {/if}

        <button
          type="button"
          class="absolute right-2.5 top-1/2 -translate-y-1/2 rounded-md p-1 text-zinc-400 hover:text-zinc-700 dark:hover:text-zinc-200"
          on:click={() => (showPassword = !showPassword)}
          tabindex="-1"
          title={showPassword ? $t("Parolayı gizle") : $t("Parolayı göster")}
        >
          {#if showPassword}
            <EyeOff size={16} />
          {:else}
            <Eye size={16} />
          {/if}
        </button>
      </div>

      {#if $passwordPrompt.error}
        <div class="mb-4 rounded-xl border border-rose-200 bg-rose-50 px-3 py-2 text-xs font-medium text-rose-700 dark:border-rose-900/60 dark:bg-rose-950/50 dark:text-rose-300">
          {$t($passwordPrompt.error)}
        </div>
      {/if}

      <div class="mt-4 flex items-center justify-end gap-2.5">
        <button
          type="button"
          class="rounded-xl border border-zinc-300 px-4 py-2 text-xs font-semibold text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:text-zinc-300 dark:hover:bg-zinc-800 transition-colors"
          disabled={$passwordPrompt.busy}
          on:click={cancelPasswordPrompt}
        >
          {$t("Vazgeç")}
        </button>
        <button
          type="submit"
          class="inline-flex items-center gap-1.5 rounded-xl bg-indigo-600 px-4 py-2 text-xs font-bold text-white shadow-md shadow-indigo-600/20 hover:bg-indigo-500 disabled:opacity-50 transition-all active:scale-95"
          disabled={$passwordPrompt.busy || !password}
        >
          <Unlock size={14} />
          {$passwordPrompt.busy ? $t("Doğrulanıyor...") : $t("Kilidi Aç ve Görüntüle")}
        </button>
      </div>
    </form>
  </div>
{/if}
