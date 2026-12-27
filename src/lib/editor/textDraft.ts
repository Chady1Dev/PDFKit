import { tick } from "svelte";
import { get, writable } from "svelte/store";
import type { Point } from "./types";

/** The inline input of the text tool. Position is in PDF points, so zooming keeps it in place. */
export interface TextDraft extends Point {
  visible: boolean;
  value: string;
  /** Where the text belongs, whatever document or page is shown by now. */
  docId: string;
  page: number;
}

export function createTextDraft() {
  const draft = writable<TextDraft>({ visible: false, x: 0, y: 0, value: "", docId: "", page: 0 });
  let inputEl: HTMLInputElement | null = null;

  return {
    /** Writable because the input binds to `value`. */
    draft,
    current: () => get(draft),
    open(pos: Point, docId: string, page: number) {
      draft.set({ visible: true, x: pos.x, y: pos.y, value: "", docId, page });
      tick().then(() => inputEl?.focus());
    },
    close() {
      draft.update((d) => ({ ...d, visible: false, value: "" }));
    },
    /** Svelte action for the input element. */
    attachInput(node: HTMLInputElement) {
      inputEl = node;
      return {
        destroy() {
          if (inputEl === node) inputEl = null;
        },
      };
    },
  };
}

export type TextDraftController = ReturnType<typeof createTextDraft>;
