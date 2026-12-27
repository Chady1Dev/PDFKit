import { invoke } from "@tauri-apps/api/core";
import { invokeBytes, invokeFrame, toBytes, unpackFrame, type Bytes } from "./ipc";

/** Mirrors `PdfInfo` in src-tauri/src/types.rs */
export interface PdfInfo {
  path: string;
  page_count: number;
  version: string;
  encrypted: boolean;
  file_size_bytes: number;
}

/** Mirrors `OpResult` in src-tauri/src/types.rs */
export interface OpResult {
  outputs: string[];
  total_pages: number;
  total_size_bytes: number;
}

/** Mirrors `CompressResult` in src-tauri/src/types.rs */
export interface CompressResult {
  output: string;
  before_bytes: number;
  after_bytes: number;
  already_optimized: boolean;
}

/** Mirrors `FormField` in src-tauri/src/types.rs */
export interface FormField {
  name: string;
  field_type: string;
  value: string;
  options?: string[];
  read_only?: boolean;
  export_value?: string | null;
}

/** Mirrors `PageRange` in src-tauri/src/commands/split.rs */
export interface PageRange {
  start: number;
  end: number;
}

/** Mirrors `OrganizePage` in src-tauri/src/commands/organize.rs */
export interface OrganizePage {
  source_page: number;
  rotate_delta: number;
}

// --- Phase 1 ---
export const getPdfInfo = (path: string) =>
  invoke<PdfInfo>("get_pdf_info", { path });

export const mergePdfs = (inputs: string[], output: string) =>
  invoke<OpResult>("merge_pdfs", { inputs, output });

export const splitPdf = (input: string, ranges: PageRange[], outputDir: string) =>
  invoke<OpResult>("split_pdf", { input, ranges, outputDir });

export const rotatePages = (input: string, pages: number[], angle: number, output: string) =>
  invoke<OpResult>("rotate_pages", { input, pages, angle, output });

export const organizePdf = (input: string, pages: OrganizePage[], output: string) =>
  invoke<OpResult>("organize_pdf", { input, pages, output });

export const imagesToPdf = (inputs: string[], output: string) =>
  invoke<OpResult>("images_to_pdf", { inputs, output });

export const writeBinaryFile = (path: string, data: Uint8Array) =>
  invokeFrame<void>("write_binary_file", { path }, [data]);

export const readBinaryFile = (path: string): Promise<Uint8Array> =>
  invokeBytes("read_binary_file", { path });

/** Mirrors `OpenDocumentMeta` in src-tauri/src/commands/document.rs */
interface OpenDocumentMeta {
  encrypted: boolean;
  page_count: number | null;
  version: string;
  size: number;
  clean: boolean;
  has_annotations: boolean;
}

export interface OpenedDocument extends OpenDocumentMeta {
  /** A view into a larger buffer; hand it to `openPdf` with `transfer`. */
  pdf: Uint8Array;
  /** Editable PDFKit annotations embedded in the file. */
  annotationsJson: string | null;
}

/**
 * Reads a PDF for the editor in one call: the bytes to display (without
 * PDFKit's own overlays if `clean`) and the embedded editable annotations.
 * With a password the bytes are decrypted.
 */
export async function openDocument(path: string, password: string | null = null): Promise<OpenedDocument> {
  const { meta, blobs } = unpackFrame<OpenDocumentMeta>(await invokeBytes("open_document", { path, password }));
  return {
    ...meta,
    pdf: blobs[0],
    annotationsJson: meta.has_annotations ? new TextDecoder().decode(blobs[1]) : null,
  };
}

export type CompressLevel = "lossless" | "balanced" | "maximum";

export const compressPdf = (input: string, output: string, level?: CompressLevel) =>
  invoke<CompressResult>("compress_pdf", { input, output, level: level ?? "lossless" });

// --- Phase 2 & 4: Security ---
export interface EncryptionPermissions {
  allow_print: boolean;
  allow_copy: boolean;
  allow_modify: boolean;
  allow_annotate: boolean;
}

export const encryptPdf = (
  input: string,
  output: string,
  userPassword: string,
  ownerPassword: string,
  permissions?: EncryptionPermissions | null,
  algorithm?: string | null,
) =>
  invoke<OpResult>("encrypt_pdf", {
    input,
    output,
    userPassword,
    ownerPassword,
    permissions: permissions ?? null,
    algorithm: algorithm ?? "aes256",
  });


export const decryptPdf = (input: string, output: string, password: string) =>
  invoke<OpResult>("decrypt_pdf", { input, output, password });

export const decryptPdfToBytes = (input: string, password: string): Promise<Uint8Array> =>
  invokeBytes("decrypt_pdf_to_bytes", { input, password });

export interface SignatureInfo {
  field_name: string;
  signer_name: string;
  issuer_name: string;
  serial_number: string | null;
  signing_time: string | null;
  reason: string | null;
  location: string | null;
  sub_filter: string;
  is_pades: boolean;
  /** Structure only, never proof of authenticity: use `status`. */
  byte_range_valid: boolean;
  covers_whole_document: boolean;
  status: "valid" | "tampered" | "invalid" | "unverifiable";
  chain_status:
    | "trusted"
    | "untrusted_root"
    | "incomplete_chain"
    | "expired"
    | "wrong_usage"
    | "untrusted"
    | "not_checked";
  status_detail: string | null;
  weak_digest: boolean;
}

export interface SignatureVerificationResult {
  has_signatures: boolean;
  signatures: SignatureInfo[];
}

export const verifyPdfSignatures = (input: string, password?: string | null) =>
  invoke<SignatureVerificationResult>("verify_pdf_signatures", { input, password: password ?? null });

export interface MetadataField {
  key: string;
  label: string;
  value: string;
}

export interface PdfMetadataReport {
  info_fields: MetadataField[];
  has_xmp_metadata: boolean;
  has_javascript: boolean;
  embedded_files_count: number;
  annotations_count: number;
  form_fields_count: number;
  has_signatures: boolean;
  signature_count: number;
}

export const inspectPdfMetadata = (input: string, password?: string | null) =>
  invoke<PdfMetadataReport>("inspect_pdf_metadata", { input, password: password ?? null });

export const sanitizePdf = (
  input: string,
  output: string,
  password?: string | null,
  removeAnnotations: boolean = false,
  flattenForms: boolean = false,
) =>
  invoke<OpResult>("sanitize_pdf", {
    input,
    output,
    password: password ?? null,
    removeAnnotations,
    flattenForms,
  });

export const addWatermark = (input: string, output: string, text: string, fontSize: number, opacity: number) =>
  invoke<OpResult>("add_watermark", { input, output, text, fontSize, opacity });

export interface WatermarkZones {
  top: boolean;
  center: boolean;
  bottom: boolean;
}

export const removeWatermark = (
  input: string,
  output: string,
  targetText?: string | null,
  zones?: WatermarkZones | null
) =>
  invoke<OpResult>("remove_watermark", {
    input,
    output,
    targetText: targetText || null,
    zones: zones ?? null,
  });

export const removeWatermarkBytes = (
  input?: string | null,
  pdfBytes?: Bytes | null,
  targetText?: string | null,
  zones?: WatermarkZones | null
): Promise<Uint8Array> =>
  invokeFrame<ArrayBuffer>(
    "remove_watermark_bytes",
    { input: input ?? null, target_text: targetText ?? null, zones: zones ?? null },
    pdfBytes ? [pdfBytes] : []
  ).then(toBytes);

/**
 * Unified Watermark Service: Single Source of Truth for removing watermarks.
 * Removes watermarks in-memory via the Rust engine; the returned bytes are not shared with anyone.
 */
export function cleanWatermarkBytes(
  inputPath: string,
  existingBytes?: Uint8Array | null,
  targetText?: string | null,
  zones?: WatermarkZones | null
): Promise<Uint8Array> {
  return removeWatermarkBytes(
    existingBytes ? null : inputPath,
    existingBytes ?? null,
    targetText ?? null,
    zones ?? null
  );
}

export const writePdfBytes = (path: string, data: Bytes) =>
  invokeFrame<OpResult>("write_pdf_bytes", { path }, [data]);

export const addPageNumbers = (input: string, output: string, fontSize: number, margin: number) =>
  invoke<OpResult>("add_page_numbers", { input, output, fontSize, margin });

export const listFormFields = (input: string) =>
  invoke<FormField[]>("list_form_fields", { input });

/** Fills form fields in memory. `document` replaces the file at `input`. */
export const fillFormBytes = (
  input: string,
  values: Record<string, string>,
  document?: Bytes | null
): Promise<Uint8Array> =>
  invokeFrame<ArrayBuffer>("fill_form_bytes", { input, values }, document ? [document] : []).then(toBytes);

export const stampImage = (
  input: string,
  output: string,
  page: number,
  imagePath: string,
  x: number,
  y: number,
  width: number,
  height: number,
) => invoke<OpResult>("stamp_image", { input, output, page, imagePath, x, y, width, height });

/** Mirrors `OverlayText` in src-tauri/src/commands/annotate.rs */
export interface OverlayTextPayload {
  /** May contain line breaks. */
  text: string;
  /** Top left corner of the text box in points, measured from the top left of the page. */
  x: number;
  y: number;
  font_size: number;
  /** `#rrggbb` */
  color: string;
  opacity?: number;
  /** Line spacing as a multiple of `font_size`. */
  line_height?: number;
}

/** Mirrors `PageOverlay` in src-tauri/src/commands/annotate.rs */
export interface PageOverlayPayload {
  page: number;
  /** Empty when the overlay only has `texts`. */
  png_data: Bytes;
  replace_page_content?: boolean;
  bbox?: [number, number, number, number] | null;
  /** Written as real, searchable text on top of the picture. */
  texts?: OverlayTextPayload[];
}

export const stampPageOverlays = (
  input: string,
  output: string,
  overlays: PageOverlayPayload[],
  editorData?: string,
  inputBytes?: Bytes | null,
) =>
  invokeFrame<OpResult>(
    "stamp_page_overlays",
    {
      input,
      output,
      editor_data: editorData ?? null,
      overlays: overlays.map(({ png_data, ...overlay }) => overlay),
    },
    [...overlays.map((overlay) => overlay.png_data), ...(inputBytes ? [inputBytes] : [])]
  );

// --- Printer API ---
export interface PrinterInfo {
  name: string;
  is_default: boolean;
}

export interface PrinterListResult {
  printers: PrinterInfo[];
  default_printer: string;
}

export interface MarginsMm {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export interface PrintOptions {
  printer_name: string;
  doc_title: string;
  copies: number;
  collate: boolean;
  orientation: "auto" | "portrait" | "landscape";
  margins: MarginsMm;
  grayscale: boolean;
  sizing: "fit" | "actual" | "shrink" | "custom";
  /** Percent of the real page size, used when `sizing` is "custom". */
  custom_scale: number;
  pages_per_sheet: 1 | 2 | 4 | 6;
  page_order: "horizontal" | "vertical";
  page_borders: boolean;
}

/** Annotations of one page as a transparent PNG covering the whole page. */
export interface PrintOverlay {
  page: number;
  png: Bytes;
}

export interface PrintDocumentJob {
  options: PrintOptions;
  source_path: string;
  /** In-memory PDF (decrypted or edited but unsaved); replaces `source_path`. */
  source_bytes: Bytes | null;
  /** 1-based page numbers in print order. */
  pages: number[];
  overlays: PrintOverlay[];
  marks_only: boolean;
}

/** A page rasterised by pdf.js, for the fallback path. */
export interface PrintRasterPage {
  png: Bytes;
  width_pt: number;
  height_pt: number;
}

export type PrintRequest =
  | { document: PrintDocumentJob }
  | { begin: { options: PrintOptions; pages: number[] } }
  | { sheet: { session: number; pages: PrintRasterPage[] } }
  | { end: { session: number } }
  | { abort: { session: number } };

export interface PrintResponse {
  /** Set when Windows cannot render the PDF; print through a session instead. */
  fallback_reason: string | null;
  /** The renderer failed halfway: the first sheets may already be on paper. */
  job_cancelled: boolean;
  session: number | null;
  /** Pages of every sheet to send in order, copies already expanded. */
  sheets: number[][];
}

/** Payload of the "print-progress" event, counted in sheets. */
export interface PrintProgress {
  done: number;
  total: number;
}

export const getSystemPrinters = () =>
  invoke<PrinterListResult>("get_system_printers");

export const openPrinterProperties = (printerName: string) =>
  invoke<boolean>("open_printer_properties", { printerName });

/** Moves the pictures and the document out of the metadata into blobs. */
export function directPrintPages(payload: PrintRequest): Promise<PrintResponse> {
  let meta: unknown = payload;
  let blobs: Bytes[] = [];
  if ("document" in payload) {
    const { source_bytes, overlays, ...job } = payload.document;
    meta = { document: { ...job, overlays: overlays.map(({ page }) => ({ page })) } };
    blobs = [...overlays.map((overlay) => overlay.png), ...(source_bytes ? [source_bytes] : [])];
  } else if ("sheet" in payload) {
    const { session, pages } = payload.sheet;
    meta = { sheet: { session, pages: pages.map(({ png, ...size }) => size) } };
    blobs = pages.map((page) => page.png);
  }
  return invokeFrame<PrintResponse>("direct_print_pages", meta, blobs);
}

// --- Helpers ---
/** True if an error of pdf.js or of the core means that a password is missing or wrong. */
export function isPasswordError(error: any): boolean {
  const text = String(error || "").toLowerCase();
  return error?.name === "PasswordException" || ["password", "encrypted", "parola"].some((word) => text.includes(word));
}

export const fmtSize = (bytes: number) =>
  bytes > 1_048_576 ? `${(bytes / 1_048_576).toFixed(1)} MB` : `${Math.max(1, bytes / 1024).toFixed(0)} KB`;

export const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;

// --- Office Export API ---
export interface PageTextExportItem {
  page: number;
  text: string;
}

export interface ConversionProgress {
  current: number;
  total: number;
  percent: number;
  stage: string;
}

export const cancelConversion = () =>
  invoke<void>("cancel_conversion");

export const exportOfficeDocument = (
  outputPath: string,
  format: "docx" | "xlsx" | "pptx" | "txt",
  docTitle: string,
  pages: PageTextExportItem[],
  language: string = "tr",
  inputPath?: string,
) =>
  invoke<void>("export_office_document", {
    inputPath: inputPath ?? null,
    outputPath,
    format,
    docTitle,
    language,
    pages,
  });

export const revealInExplorer = (path: string) =>
  invoke<void>("reveal_in_explorer", { path });

export interface PythonEnvStatus {
  installed: boolean;
  command: string | null;
  version: string | null;
  packages_ready: boolean;
  missing_packages: string[];
}

export const checkPythonEnvironment = () =>
  invoke<PythonEnvStatus>("check_python_environment");

export const openExternalUrl = (url: string) =>
  invoke<void>("open_external_url", { url });

export const installPythonRuntime = () =>
  invoke<string>("install_python_runtime");

export const installPythonPackages = () =>
  invoke<string>("install_python_packages");

// --- PDF Comparison API ---

export type CompareMode = "auto" | "text_only" | "visual_only" | "content_structure";

export type ChangeLayer = "text" | "visual" | "structure";

export type ChangeCategory =
  | "text"
  | "formatting"
  | "images_graphics"
  | "annotations"
  | "forms"
  | "header_footer"
  | "background"
  | "pages";

export type ChangeKind =
  | "text_added"
  | "text_deleted"
  | "text_modified"
  | "text_moved"
  | "line_paragraph_changed"
  | "formatting_changed"
  | "layout_shifted"
  | "image_added"
  | "image_deleted"
  | "image_modified"
  | "image_moved"
  | "vector_changed"
  | "table_changed"
  | "visual_region_diff"
  | "annotation_added"
  | "annotation_deleted"
  | "annotation_modified"
  | "form_field_added"
  | "form_field_deleted"
  | "form_field_modified"
  | "header_footer_changed"
  | "background_changed"
  | "page_added"
  | "page_deleted"
  | "page_moved"
  | "page_geometry_changed";

export interface NormalizationOptions {
  ignore_case: boolean;
  ignore_whitespace: boolean;
  normalize_hyphenation: boolean;
  unicode_normalization: boolean;
  normalize_ligatures: boolean;
}

export interface CompareOptions {
  mode: CompareMode;
  normalization: NormalizationOptions;
  visual_tolerance: number;
  ignore_antialiasing: boolean;
  min_page_similarity: number;
  left_password?: string | null;
  right_password?: string | null;
}

export interface BoundingBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface DiffChangeItem {
  id: string;
  layer: ChangeLayer;
  category: ChangeCategory;
  kind: ChangeKind;
  left_page: number | null;
  right_page: number | null;
  left_rect: BoundingBox | null;
  right_rect: BoundingBox | null;
  title: string;
  detail: string;
  before_text: string | null;
  after_text: string | null;
  is_heuristic: boolean;
  confidence: number;
}

export type PageMatchStatus = "identical" | "modified" | "moved" | "deleted" | "added";

export interface PageAlignment {
  left_page: number | null;
  right_page: number | null;
  status: PageMatchStatus;
  similarity: number;
  low_confidence: boolean;
  geometry_differs: boolean;
  is_scanned: boolean;
  left_dimensions: [number, number] | null;
  right_dimensions: [number, number] | null;
  left_rotation: number;
  right_rotation: number;
}

export interface ComparisonSummary {
  total_changes: number;
  text_added_count: number;
  text_deleted_count: number;
  text_modified_count: number;
  text_moved_count: number;
  formatting_changes_count: number;
  visual_changes_count: number;
  image_graphic_changes_count: number;
  annotation_changes_count: number;
  form_changes_count: number;
  header_footer_changes_count: number;
  background_changes_count: number;
  pages_added_count: number;
  pages_deleted_count: number;
  pages_moved_count: number;
  pages_modified_count: number;
  pages_identical_count: number;
  changed_left_pages: number[];
  changed_right_pages: number[];
}

export interface EnrichedTextSpan {
  text: string;
  x: number;
  y: number;
  width: number;
  height: number;
  font_name?: string;
  font_size?: number;
}

export interface EnrichedPageData {
  page: number;
  spans: EnrichedTextSpan[];
}

export interface ComparisonResult {
  left_path: string;
  right_path: string;
  left_page_count: number;
  right_page_count: number;
  mode: CompareMode;
  options: CompareOptions;
  alignments: PageAlignment[];
  changes: DiffChangeItem[];
  summary: ComparisonSummary;
  uncertainties: string[];
  limitations: string[];
  duration_ms: number;
}

export interface RasterCompareRequest {
  left_page: number;
  right_page: number;
  left_png: Bytes;
  right_png: Bytes;
  left_dims_pt: [number, number];
  right_dims_pt: [number, number];
  tolerance: number;
  ignore_antialiasing: boolean;
  exclude_rects_pt: BoundingBox[];
}

export interface RasterCompareResult {
  left_page: number;
  right_page: number;
  diff_ratio: number;
  changed_pixel_count: number;
  total_pixel_count: number;
  geometry_compatible: boolean;
  geometry_warning: string | null;
  regions_pt: BoundingBox[];
  heatmap_png: Uint8Array | null;
}

export const comparePdfs = (
  leftPath: string,
  rightPath: string,
  options?: CompareOptions | null,
  leftEnriched?: EnrichedPageData[] | null,
  rightEnriched?: EnrichedPageData[] | null,
) =>
  invoke<ComparisonResult>("compare_pdfs", {
    leftPath,
    rightPath,
    options: options ?? null,
    leftEnriched: leftEnriched ?? null,
    rightEnriched: rightEnriched ?? null,
  });

export async function comparePageRasters(request: RasterCompareRequest): Promise<RasterCompareResult> {
  const { left_png, right_png, ...meta } = request;
  const { meta: result, blobs } = unpackFrame<RasterCompareResult>(
    await invokeFrame<ArrayBuffer>("compare_page_rasters", meta, [left_png, right_png]),
  );
  return { ...result, heatmap_png: blobs[0] ?? null };
}

export const cancelComparison = () =>
  invoke<void>("cancel_comparison");

export const exportComparisonReport = (
  result: ComparisonResult,
  outputPath: string,
  format: "json" | "csv" | "html",
) =>
  invoke<OpResult>("export_comparison_report", {
    result,
    outputPath,
    format,
  });

