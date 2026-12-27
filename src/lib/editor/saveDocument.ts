/** Writes an open document, with its annotations and form values, to disk. */
import { tick } from "svelte";
import { get } from "svelte/store";
import { save } from "@tauri-apps/plugin-dialog";
import {
  baseName, fillFormBytes, openDocument, stampPageOverlays, type OpResult, type PageOverlayPayload,
} from "../api";
import { logActivity } from "../activityStore";
import { closePdfDocument, findDocument, openDocs, updateDocument, type Annotation, type OpenDocument } from "../docStore";
import { errorText, msg, tr } from "../i18n";
import { openPdf, type PdfDocHandle } from "../pdf";
import { pushToast } from "../stores";
import { copyAnnotation } from "./annotationOps";
import { buildPageOverlays } from "./pageOverlays";

const messages = {
  nothingToSave: () => tr("Kaydedilecek yeni bir değişiklik yok."),
  /** Stored in the activity log, which translates it when it is shown. */
  activity: msg("Düzenlendi & Kaydedildi"),
  showInFolder: () => tr("Klasöre Git"),
  saved: (name: string, n: number) => tr("Başarıyla kaydedildi: {name} ({n} sayfa)", { name, n }),
  openInOtherTab: (name: string) =>
    tr("{name} başka bir sekmede açık. O sekmeyi kapatın veya farklı bir ad seçin.", { name }),
  failed: (e: unknown) => tr("Kaydetme hatası: {error}", { error: errorText(e) }),
  notShownAgain: (name: string) =>
    tr("{name} kaydedildi ama yeniden açılamadı. Sekme kapatıldı; dosyayı tekrar açabilirsiniz.", { name }),
};

export interface SaveHost {
  /** Undo steps from before the save would bring back what is no longer in the file. */
  forgetHistory(docId: string): void;
  setBusy(busy: boolean): void;
}

/** What a user has to agree to before a document is saved. */
export type SaveConfirmation = "unprotected" | "redaction";

export function neededConfirmations(docId: string): SaveConfirmation[] {
  const doc = findDocument(docId);
  const needed: SaveConfirmation[] = [];
  // Without changes the file is only copied and keeps its password.
  if (doc?.isProtected && doc.hasUnsavedChanges) needed.push("unprotected");
  if (doc && hasRedactions(doc)) needed.push("redaction");
  return needed;
}

function hasRedactions(doc: OpenDocument): boolean {
  return Object.values(doc.annotations).some((list) => (list || []).some((item) => item.type === "redact"));
}

/** `C:\x\rapor.pdf` becomes `C:\x\rapor_censored.pdf`. */
function censoredPath(originalPath: string): string {
  const dir = originalPath.replace(/[\\/][^\\/]+$/, "");
  const fileName = baseName(originalPath);
  const dotIdx = fileName.lastIndexOf(".");
  const stem = dotIdx > 0 ? fileName.slice(0, dotIdx) : fileName;
  const ext = dotIdx > 0 ? fileName.slice(dotIdx) : ".pdf";
  const censoredStem = stem.endsWith("_censored") || stem.endsWith("_cencored") ? stem : `${stem}_censored`;
  return dir ? `${dir}\\${censoredStem}${ext}` : `${censoredStem}${ext}`;
}

/** Another place helps: the messages of `replace_file` in src-tauri/src/commands/annotate.rs. */
function isTargetBlocked(e: unknown): boolean {
  const message = String((e as Error)?.message ?? e ?? "");
  // Parts of messages as the core writes them
  return ["açık (!). Lütfen", "salt okunur olduğu", "yazma izniniz yok", "Klasör bulunamadı"].some((part) => message.includes(part)); // i18n-ignore
}

const normalized = (path: string) => path.toLowerCase().replace(/\\/g, "/");

/** Documents being written now. A second save of the same one is ignored until the first is done. */
const saving = new Set<string>();

/** Saves the document with this id, even if another tab is opened meanwhile. */
export async function saveDocument(host: SaveHost, docId: string, forceSaveAs = false): Promise<void> {
  if (saving.has(docId)) return;
  saving.add(docId);
  try {
    await saveWithDialogs(host, docId, forceSaveAs);
  } finally {
    saving.delete(docId);
  }
}

async function saveWithDialogs(host: SaveHost, docId: string, forceSaveAs: boolean) {
  let askForPath = forceSaveAs;
  while (true) {
    const doc = findDocument(docId);
    if (!doc) return;
    if (!doc.hasUnsavedChanges && !forceSaveAs) {
      pushToast(messages.nothingToSave(), "info");
      return;
    }

    let outputPath = doc.path;
    // Redaction cannot be undone, so the original is never overwritten without asking.
    const redacted = hasRedactions(doc);
    if (askForPath || redacted || !outputPath) {
      const defaultPath = redacted ? censoredPath(doc.path) : doc.path;
      const selected = await save({ filters: [{ name: "PDF", extensions: ["pdf"] }], defaultPath });
      if (!selected) return;
      outputPath = selected;
    }
    if (get(openDocs).some((d) => d.id !== docId && normalized(d.path) === normalized(outputPath))) {
      pushToast(messages.openInOtherTab(baseName(outputPath)), "error");
      askForPath = true;
      continue;
    }

    host.setBusy(true);
    try {
      if (doc.hasUnsavedChanges) await writeDocument(host, docId, outputPath);
      else await copyDocument(docId, outputPath);
      return;
    } catch (e) {
      if (!isTargetBlocked(e)) {
        pushToast(messages.failed(e), "error");
        return;
      }
      pushToast(errorText(e), "error");
      askForPath = true;
    } finally {
      host.setBusy(false);
    }
  }
}

/** "Save as" without any changes: the new file is an exact copy, password included. */
async function copyDocument(docId: string, outputPath: string) {
  const { path, pageCount } = findDocument(docId)!;
  await stampPageOverlays(path, outputPath, []);
  updateDocument(docId, { path: outputPath, name: baseName(outputPath) });
  announce(outputPath, pageCount);
}

function announce(path: string, pageCount: number) {
  const name = baseName(path);
  logActivity([name], messages.activity, path);
  pushToast(messages.saved(name, pageCount), "success", { label: messages.showInFolder(), path });
}

type PageAnnotations = Record<number, Annotation[]>;

const isEmpty = (list: Annotation[] | undefined) => !list || list.length === 0;
/** The decoded picture is no data; it is made again from `imageData`. */
const toJson = (value: unknown) => JSON.stringify(value, (key, v) => (key === "imageEl" ? undefined : v));

async function writeDocument(host: SaveHost, docId: string, outputPath: string) {
  // The user can go on working during the save, so this is the state that gets saved.
  const doc = findDocument(docId)!;
  const formValues = { ...doc.formValues };
  const annotations: PageAnnotations = {};
  for (const [page, list] of Object.entries(doc.annotations)) {
    if (!isEmpty(list)) annotations[Number(page)] = list.map(copyAnnotation);
  }

  let bytes = doc.cleanPdfBytes ?? doc.decryptedBytes ?? null;
  const redacting = hasRedactions(doc);
  // Redacted pages become pictures. Values that no program has drawn yet would be missing there,
  // so the form is filled in even if the user changed nothing.
  const fillsForm = Object.keys(formValues).length > 0 || (redacting && (await doc.handle.hasFormFields()));
  if (fillsForm) bytes = await fillFormBytes(doc.path, formValues, bytes);

  // New form values are not in the document shown so far.
  const source = redacting && fillsForm ? await openPdf(doc.path, bytes!) : doc.handle;
  const overlays: PageOverlayPayload[] = [];
  /** Redactions, and whatever lay under them, are part of the page image from here on. */
  const editable: PageAnnotations = {};
  try {
    for (const page of Object.keys(annotations).map(Number)) {
      const result = await buildPageOverlays(source, page, annotations[page]);
      overlays.push(...result.overlays);
      if (result.editable.length > 0) editable[page] = result.editable;
    }
  } finally {
    if (source !== doc.handle) await source.destroy();
  }

  // The annotations are embedded into the PDF, so that they can be edited again after reopening.
  // An empty object removes the ones saved earlier.
  const result: OpResult = await stampPageOverlays(doc.path, outputPath, overlays, toJson(editable), bytes);
  announce(outputPath, result.total_pages);
  await showSavedFile(host, doc, outputPath, { annotations, editable, formValues });
  if (redacting || bytes) host.forgetHistory(docId);
}

interface SavedState {
  /** Annotations and form values when the save began. */
  annotations: PageAnnotations;
  formValues: Record<string, string>;
  /** What is left of the annotations now. */
  editable: PageAnnotations;
}

/** Replaces the document in its tab by the file just written. Later changes of the user are kept. */
async function showSavedFile(host: SaveHost, before: OpenDocument, path: string, saved: SavedState) {
  const { id, handle: previous } = before;
  let handle: PdfDocHandle;
  try {
    handle = await reopen(path);
  } catch (e) {
    // The old content must not stay: it could be saved again, with everything that was redacted.
    console.warn("Saved file could not be opened again:", e);
    await closePdfDocument(id);
    host.forgetHistory(id);
    pushToast(messages.notShownAgain(baseName(path)), "error");
    return;
  }

  const now = findDocument(id);
  if (!now || now.handle !== previous) {
    // Closed, or its content was exchanged meanwhile and is still unsaved.
    await handle.destroy();
    return;
  }

  let changed = false;
  const annotations: PageAnnotations = {};
  for (const page of new Set([...Object.keys(saved.annotations), ...Object.keys(now.annotations)].map(Number))) {
    const current = now.annotations[page] ?? [];
    let list = saved.editable[page] ?? [];
    if (toJson(current) !== toJson(saved.annotations[page] ?? [])) {
      const kept = new Set(list.map((item) => item.id));
      const gone = new Set((saved.annotations[page] ?? []).map((item) => item.id).filter((itemId) => !kept.has(itemId)));
      list = current.filter((item) => !gone.has(item.id));
      changed = true;
    }
    if (list.length > 0) annotations[page] = list;
  }
  const formValues = Object.fromEntries(
    Object.entries(now.formValues ?? {}).filter(([name, value]) => saved.formValues[name] !== value)
  );

  updateDocument(id, {
    path,
    name: baseName(path),
    handle,
    annotations,
    formValues,
    hasUnsavedChanges: changed || Object.keys(formValues).length > 0,
    // The file on disk is now the only source of the document.
    cleanPdfBytes: undefined,
    decryptedBytes: undefined,
    unlockedPassword: undefined,
    isProtected: false,
  });
  // The pages let go of the old document first.
  await tick();
  await previous.destroy();
}

/** A virus scanner may hold a new file for a moment, hence the second attempt. */
async function reopen(path: string): Promise<PdfDocHandle> {
  const load = async () => openPdf(path, (await openDocument(path)).pdf, { transfer: true });
  return load().catch(async () => {
    await new Promise((resolve) => setTimeout(resolve, 500));
    return load();
  });
}
