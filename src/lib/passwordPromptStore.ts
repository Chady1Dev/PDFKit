import { writable, get } from "svelte/store";
import { baseName, decryptPdfToBytes } from "./api";
import { errorText, msg, tr } from "./i18n";

export interface PasswordPromptState {
  path: string;
  fileName: string;
  error: string | null;
  busy: boolean;
}

export interface UnlockedPdfResult {
  bytes: Uint8Array;
  password: string;
}

export const passwordPrompt = writable<PasswordPromptState | null>(null);

let activeResolve: ((result: UnlockedPdfResult | null) => void) | null = null;
let promptQueue: Promise<unknown> = Promise.resolve();

/**
 * Unlocks an encrypted PDF in memory.
 * First attempts an empty user password silently (owner-only protected PDFs).
 * If a user password is required, opens the PasswordModal and awaits user input.
 * Returns `{ bytes, password }` on success or `null` if the user cancels.
 */
export function unlockPdfWithPrompt(path: string): Promise<UnlockedPdfResult | null> {
  const run = async (): Promise<UnlockedPdfResult | null> => {
    try {
      const silentBytes = await decryptPdfToBytes(path, "");
      if (silentBytes && silentBytes.length > 0) {
        return { bytes: silentBytes, password: "" };
      }
    } catch {
      // User password required — fall through to interactive modal
    }

    return new Promise<UnlockedPdfResult | null>((resolve) => {
      activeResolve = resolve;
      passwordPrompt.set({
        path,
        fileName: baseName(path),
        error: null,
        busy: false,
      });
    });
  };

  const queued = promptQueue.then(run, run);
  promptQueue = queued.catch(() => {});
  return queued;
}

export async function submitPasswordPrompt(password: string): Promise<void> {
  const current = get(passwordPrompt);
  if (!current || current.busy) return;

  passwordPrompt.update((s) => (s ? { ...s, busy: true, error: null } : null));

  try {
    const bytes = await decryptPdfToBytes(current.path, password);
    const resolve = activeResolve;
    activeResolve = null;
    passwordPrompt.set(null);
    resolve?.({ bytes, password });
  } catch (e) {
    const reason = errorText(e);
    const isWrong = reason === tr("Parola yanlış.");
    passwordPrompt.update((s) =>
      s
        ? {
            ...s,
            busy: false,
            error: isWrong ? msg("Girilen parola hatalı. Lütfen tekrar deneyin.") : reason,
          }
        : null
    );
  }
}

export function cancelPasswordPrompt(): void {
  const resolve = activeResolve;
  activeResolve = null;
  passwordPrompt.set(null);
  resolve?.(null);
}
