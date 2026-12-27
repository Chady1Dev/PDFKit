/** Keyboard shortcuts of the editor. */

export interface ShortcutActions {
  hasDocument(): boolean;
  hasSelection(): boolean;
  hasClipboard(): boolean;
  isTypingOnPage(): boolean;
  isReadingMode(): boolean;
  isSearchOpen(): boolean;

  cancelTyping(): void;
  /** Opens the search bar, or goes back to it when it is open. */
  openSearch(): void;
  closeSearch(): void;
  save(saveAs: boolean): void;
  print(): void;
  openFile(): void;
  closeTab(): void;
  copy(): void;
  paste(): void;
  undo(): void;
  redo(): void;
  deleteSelection(): void;
  clearSelection(): void;
  useSelectTool(): void;
  zoomBy(delta: number): void;
  zoomTo(scale: number): void;
  /** Goes `delta` pages on. Returns false at either end of the document. */
  stepPage(delta: 1 | -1): boolean;
  goToFirstPage(): void;
  goToLastPage(): void;
  toggleReadingMode(): void;
}

function isFormControl(target: EventTarget | null): boolean {
  const tag = (target as HTMLElement | null)?.tagName;
  return tag === "INPUT" || tag === "SELECT" || tag === "TEXTAREA";
}

export function handleEditorShortcut(e: KeyboardEvent, a: ShortcutActions) {
  const isCtrl = e.ctrlKey || e.metaKey;
  // Letters are compared in lower case so that Caps Lock does not matter.
  const key = e.key?.length === 1 ? e.key.toLowerCase() : e.key;

  // The webview must never reload: that would drop unsaved work.
  if (key === "F5" || (isCtrl && key === "r")) {
    e.preventDefault();
    return;
  }

  if (isCtrl && handleGlobalShortcut(e, key, a)) return;

  if (a.isTypingOnPage()) {
    if (key === "Escape") {
      e.preventDefault();
      a.cancelTyping();
    }
    return;
  }

  // Everything below would get in the way of typing.
  if (isFormControl(e.target)) return;

  const handled = isCtrl ? handleCtrlShortcut(e, key, a) : handlePlainKey(key, a);
  if (handled) e.preventDefault();
}

/** Shortcuts that also work while an input has the focus. */
function handleGlobalShortcut(e: KeyboardEvent, key: string, a: ShortcutActions): boolean {
  switch (key) {
    case "f":
      // Always swallowed, otherwise the webview opens its own search bar.
      e.preventDefault();
      if (a.hasDocument()) a.openSearch();
      return true;
    case "s":
      e.preventDefault();
      a.save(e.shiftKey);
      return true;
    case "p":
      e.preventDefault();
      if (a.hasDocument()) a.print();
      return true;
  }
  return false;
}

/** Returns true when the key was used, so that the browser must not act on it. */
function handleCtrlShortcut(e: KeyboardEvent, key: string, a: ShortcutActions): boolean {
  switch (key) {
    case "c":
      // Without a selected object the browser copies the selected text.
      if (!a.hasSelection()) return false;
      a.copy();
      return true;
    case "v":
      if (!a.hasClipboard()) return false;
      a.paste();
      return true;
    case "d":
      if (!a.hasSelection()) return false;
      a.copy();
      a.paste();
      return true;
    case "o":
      a.openFile();
      return true;
    case "w":
      if (a.hasDocument()) a.closeTab();
      return true;
    case "z":
      if (e.shiftKey) a.redo();
      else a.undo();
      return true;
    case "y":
      a.redo();
      return true;
    case "+":
    case "=":
      a.zoomBy(0.2);
      return true;
    case "-":
      a.zoomBy(-0.2);
      return true;
    case "0":
      a.zoomTo(1.5);
      return true;
    case "1":
      a.zoomTo(1.0);
      return true;
    case "Home":
      a.goToFirstPage();
      return true;
    case "End":
      a.goToLastPage();
      return true;
  }
  return false;
}

function handlePlainKey(key: string, a: ShortcutActions): boolean {
  switch (key) {
    case "PageUp":
    case "ArrowLeft":
      return a.stepPage(-1);
    case "PageDown":
    case "ArrowRight":
      return a.stepPage(1);
    case "Home":
      a.goToFirstPage();
      return true;
    case "End":
      a.goToLastPage();
      return true;
    case "F11":
      a.toggleReadingMode();
      return true;
    case "Delete":
    case "Backspace":
      if (!a.hasSelection() || !a.hasDocument()) return false;
      a.deleteSelection();
      return true;
    case "Escape":
      // One press takes back one thing, from the outermost to the innermost.
      if (a.isReadingMode()) a.toggleReadingMode();
      else if (a.isSearchOpen()) a.closeSearch();
      else if (a.hasSelection()) a.clearSelection();
      else a.useSelectTool();
      return true;
  }
  return false;
}
