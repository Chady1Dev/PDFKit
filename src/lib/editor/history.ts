import { writable, type Readable } from "svelte/store";
import type { Annotation } from "../docStore";

export interface HistoryEntry {
  page: number;
  annotations: Annotation[];
  type?: "annotations" | "watermark";
  /** Watermark entries only: document bytes to go back to (null means the file on disk). */
  cleanPdfBytes?: Uint8Array | null;
  /** Watermark entries only: unsaved flag to go back to. */
  wasUnsaved?: boolean;
}

/** Depth limit applied by ordinary annotation edits. */
export const MAX_UNDO_DEPTH = 40;

/** Copies annotations deeply enough that later moves and resizes do not alter the snapshot. */
export function snapshotAnnotations(list: Annotation[]): Annotation[] {
  return list.map((a) => ({
    ...a,
    points: a.points ? a.points.map((p) => ({ ...p })) : undefined,
  }));
}

/** Undo and redo stacks, kept separately for every open document. */
export class DocumentHistory {
  private undoStacks: Record<string, HistoryEntry[]> = {};
  private redoStacks: Record<string, HistoryEntry[]> = {};
  private versionStore = writable(0);

  /** Changes on every operation so that `$:` statements can re-evaluate canUndo/canRedo. */
  readonly version: Readable<number> = { subscribe: this.versionStore.subscribe };

  /** Records the state before a new edit. This drops the redo branch. */
  record(docId: string, entry: HistoryEntry, maxDepth = Infinity) {
    const stack = (this.undoStacks[docId] ??= []);
    stack.push(entry);
    if (stack.length > maxDepth) stack.shift();
    this.redoStacks[docId] = [];
    this.bump();
  }

  canUndo(docId: string): boolean {
    return (this.undoStacks[docId]?.length ?? 0) > 0;
  }

  canRedo(docId: string): boolean {
    return (this.redoStacks[docId]?.length ?? 0) > 0;
  }

  /**
   * Takes the newest undo entry and stores `current(entry)`, the state being left,
   * for redo. Returns null when there is nothing to undo.
   */
  undo(docId: string, current: (entry: HistoryEntry) => HistoryEntry): HistoryEntry | null {
    return this.shift(this.undoStacks, this.redoStacks, docId, current);
  }

  redo(docId: string, current: (entry: HistoryEntry) => HistoryEntry): HistoryEntry | null {
    return this.shift(this.redoStacks, this.undoStacks, docId, current);
  }

  /** Drops all steps of a document. */
  forget(docId: string) {
    delete this.undoStacks[docId];
    delete this.redoStacks[docId];
    this.bump();
  }

  private shift(
    from: Record<string, HistoryEntry[]>,
    to: Record<string, HistoryEntry[]>,
    docId: string,
    current: (entry: HistoryEntry) => HistoryEntry
  ): HistoryEntry | null {
    const entry = from[docId]?.pop();
    if (!entry) return null;
    (to[docId] ??= []).push(current(entry));
    this.bump();
    return entry;
  }

  private bump() {
    this.versionStore.update((v) => v + 1);
  }
}
