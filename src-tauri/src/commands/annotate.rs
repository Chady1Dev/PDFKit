use crate::commands::redaction::{drop_unused_entries, purge_pages};
use crate::error::PdfError;
use crate::fonts::{embed_unicode_font, system_font, TrueTypeInfo};
use crate::ipc::Frame;
use crate::load::{load_pdf, load_pdf_bytes};
use crate::pdfutil::{
    add_page_resource, append_isolated_content, concat, ensure_helvetica, escape_pdf_text,
    helvetica_font, media_box, page_content_refs, page_resources, prune_unreachable, Matrix, PageView,
    PDFKIT_FONT_NAME,
};
use crate::types::OpResult;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use lopdf::content::{Content, Operation};
use lopdf::{Dictionary, Document, Encoding, Object, ObjectId, Stream};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, ErrorKind, Write};
use std::ops::Deref;
use std::path::Path;
use tauri::ipc::{Request, Response};

/// One layer to put on a page. Coordinates refer to the page as displayed
/// (CropBox, turned by `/Rotate`), in points.
#[derive(Debug, Default, Deserialize)]
pub struct PageOverlay {
    pub page: u32,
    /// Picture of the layer; may be empty when only `texts` are drawn.
    /// Travels as a blob, not in the metadata.
    #[serde(skip)]
    pub png_data: Vec<u8>,
    /// Redaction: the picture replaces the page and everything it contained.
    #[serde(default)]
    pub replace_page_content: bool,
    /// `[x, y, width, height]` of the picture, origin bottom-left, y up.
    /// The whole displayed page when absent.
    #[serde(default)]
    pub bbox: Option<[f64; 4]>,
    /// Real, selectable text drawn on top of the picture.
    #[serde(default)]
    pub texts: Vec<OverlayText>,
}

/// Text written with an embedded font instead of being rasterized.
#[derive(Debug, Clone, Deserialize)]
pub struct OverlayText {
    /// May contain line breaks.
    pub text: String,
    /// Left edge of the text box.
    pub x: f64,
    /// Top edge of the text box, measured DOWN from the top of the page.
    pub y: f64,
    pub font_size: f64,
    /// `#rrggbb`
    #[serde(default)]
    pub color: String,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    /// Line spacing as a multiple of `font_size` (default 1.2).
    #[serde(default)]
    pub line_height: Option<f64>,
}

fn default_opacity() -> f64 {
    1.0
}

/// Resource names of PDFKit's own additions. The Unicode font must not be
/// called `PK_Font`: that name marks page numbers.
const UNICODE_FONT_NAME: &str = "PK_Uni";
const GRAPHICS_STATE_NAME: &str = "PK_GS";
const OVERLAY_IMAGE_NAME: &str = "ImOvl";
const REDACTION_IMAGE_NAME: &str = "PK_Redact";
/// Entries of an overlay stream: the page the annotations were made on, and
/// how that page was shown. See [`sync_editor_data`].
const OVERLAY_PAGE: &str = "PDFKit_Page";
const OVERLAY_VIEW: &str = "PDFKit_View";
const DEFAULT_LINE_HEIGHT: f64 = 1.2;

const FILE_IN_USE: &str =
    "Dosya başka bir programda açık (!). Lütfen dosyayı diğer programda kapatın veya 'Farklı Kaydet' ile kaydedin.";

#[derive(Debug, serde::Serialize)]
pub struct EditorLoadResult {
    pub annotations_json: Option<String>,
    pub clean_pdf_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize)]
pub struct WatermarkZones {
    #[serde(default = "default_zone_val")]
    pub top: bool,
    #[serde(default = "default_zone_val")]
    pub center: bool,
    #[serde(default = "default_zone_val")]
    pub bottom: bool,
}

fn default_zone_val() -> bool {
    true
}

impl Default for WatermarkZones {
    fn default() -> Self {
        Self {
            top: true,
            center: true,
            bottom: true,
        }
    }
}

impl WatermarkZones {
    pub fn all(&self) -> bool {
        self.top && self.center && self.bottom
    }

    pub fn none(&self) -> bool {
        !self.top && !self.center && !self.bottom
    }
}

/// Runs `work` on a frame request, off the IPC thread.
async fn with_frame<T, F>(request: Request<'_>, work: F) -> Result<T, PdfError>
where
    T: Send + 'static,
    F: FnOnce(&Frame) -> Result<T, PdfError> + Send + 'static,
{
    let frame = Frame::from_request(&request)?;
    tauri::async_runtime::spawn_blocking(move || work(&frame))
        .await
        .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Applies transparent PNG overlays (drawings, text, annotations, signatures)
/// to the respective pages in the PDF document, and embeds editable editor metadata.
#[tauri::command]
pub async fn stamp_page_overlays(request: Request<'_>) -> Result<OpResult, PdfError> {
    with_frame(request, stamp_frame).await
}

#[derive(Debug, Deserialize)]
struct StampMeta {
    input: String,
    output: String,
    overlays: Vec<PageOverlay>,
    editor_data: Option<String>,
}

/// Blobs: the PNG of every overlay in order (empty if it has none), then
/// optionally the document itself, which replaces the file at `input`.
pub fn stamp_frame(frame: &Frame) -> Result<OpResult, PdfError> {
    let mut meta: StampMeta = frame.meta()?;
    let (pictures, document) = frame.blobs_and_optional(meta.overlays.len())?;
    for (overlay, png) in meta.overlays.iter_mut().zip(pictures) {
        overlay.png_data = png.to_vec();
    }
    apply_overlays(
        Path::new(&meta.input),
        document,
        Path::new(&meta.output),
        meta.overlays,
        meta.editor_data,
    )
}

/// Adds a diagonal text watermark to every page.
///
/// Written with an embedded subset of a system font, so Turkish letters are
/// kept, and centered on the displayed page at 45°.
#[tauri::command]
pub async fn add_watermark(
    input: String,
    output: String,
    text: String,
    font_size: f64,
    opacity: f64,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        apply_watermark(Path::new(&input), Path::new(&output), &text, font_size, opacity, system_font())
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Adds "1 / N" style page numbers at the bottom center of every page.
#[tauri::command]
pub async fn add_page_numbers(
    input: String,
    output: String,
    font_size: f64,
    margin: f64,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        apply_page_numbers(Path::new(&input), Path::new(&output), font_size, margin)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Removes watermarks and stamps from every page of the document.
/// Detects dedicated watermark content streams, annotations, marked artifacts,
/// or specific target text across regional zones.
#[tauri::command]
pub async fn remove_watermark(
    input: String,
    output: String,
    target_text: Option<String>,
    zones: Option<WatermarkZones>,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        remove_watermark_doc(Path::new(&input), Path::new(&output), target_text.as_deref(), zones.as_ref())
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Removes watermarks and stamps directly in-memory, returning the cleaned PDF bytes.
#[tauri::command]
pub async fn remove_watermark_bytes(request: Request<'_>) -> Result<Response, PdfError> {
    with_frame(request, |frame| clean_watermark_frame(frame).map(Response::new)).await
}

#[derive(Debug, Deserialize)]
struct CleanWatermarkMeta {
    input: Option<String>,
    target_text: Option<String>,
    zones: Option<WatermarkZones>,
}

/// Blob: optionally the document itself, which replaces the file at `input`.
pub fn clean_watermark_frame(frame: &Frame) -> Result<Vec<u8>, PdfError> {
    let meta: CleanWatermarkMeta = frame.meta()?;
    let (_, document) = frame.blobs_and_optional(0)?;
    let mut doc = match (document, &meta.input) {
        (Some(bytes), _) => load_pdf_bytes(bytes, None)?,
        (None, Some(path)) => load_pdf(Path::new(path))?,
        (None, None) => {
            return Err(PdfError::Custom("Girdi PDF dosyası veya verisi belirtilmedi".into()))
        }
    };
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    // The editor draws the saved annotations itself; left in the page they
    // would show twice and stay behind when one is moved or deleted.
    strip_pdfkit_overlays(&mut doc);
    clean_doc_watermarks(&mut doc, meta.target_text.as_deref(), meta.zones.as_ref())?;

    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Directly writes PDF bytes to disk safely.
#[tauri::command]
pub async fn write_pdf_bytes(request: Request<'_>) -> Result<OpResult, PdfError> {
    with_frame(request, write_pdf_frame).await
}

#[derive(Debug, Deserialize)]
struct WritePdfMeta {
    path: String,
}

/// Blob: the document.
pub fn write_pdf_frame(frame: &Frame) -> Result<OpResult, PdfError> {
    let WritePdfMeta { path } = frame.meta()?;
    let data = frame.blob(0)?;
    let target = Path::new(&path);
    crate::pdfutil::validate_output_path(target, &["pdf"])?;

    if let Some(parent) = target.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    replace_file(target, |file| Ok(file.write_all(data)?))?;
    let total_pages = Document::load_mem(data).map_or(0, |doc| doc.get_pages().len() as u32);
    Ok(OpResult {
        outputs: vec![path],
        total_pages,
        total_size_bytes: data.len() as u64,
    })
}

/// Cleans watermark content, Form XObjects, and metadata from an open Document.
pub fn clean_doc_watermarks(
    doc: &mut Document,
    target_text: Option<&str>,
    zones: Option<&WatermarkZones>,
) -> Result<u32, PdfError> {
    let default_zones = WatermarkZones::default();
    let active_zones = zones.unwrap_or(&default_zones);

    let page_ids: Vec<lopdf::ObjectId> = doc.page_iter().collect();
    if page_ids.is_empty() {
        return Err(PdfError::EmptyOutput);
    }
    let page_count = page_ids.len() as u32;

    let clean_target = target_text
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());

    // Clean Document Catalog /PieceInfo if present (only when center/global watermarks enabled)
    if active_zones.center {
        if let Ok(catalog_id) = doc.trailer.get(b"Root").and_then(|r| r.as_reference()) {
            if let Ok(catalog_dict) = doc.get_object_mut(catalog_id).and_then(|o| o.as_dict_mut()) {
                if catalog_dict.get(b"PieceInfo").is_ok() {
                    catalog_dict.remove(b"PieceInfo");
                }
            }
        }
    }

    for page_id in &page_ids {
        clean_page_watermarks(doc, *page_id, clean_target, active_zones)?;
    }

    // Font and opacity entries of a removed PDFKit watermark
    drop_unused_entries(doc, &page_ids, &[UNICODE_FONT_NAME, GRAPHICS_STATE_NAME]);
    prune_unreachable(doc);
    doc.compress();
    Ok(page_count)
}

pub fn remove_watermark_doc(
    input: &Path,
    output: &Path,
    target_text: Option<&str>,
    zones: Option<&WatermarkZones>,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    let page_count = clean_doc_watermarks(&mut doc, target_text, zones)?;

    // Check if input and output point to the same file (safe atomic write)
    let is_same = input == output
        || std::fs::canonicalize(input).ok() == std::fs::canonicalize(output).ok();

    if is_same {
        let temp_output = output.with_file_name(format!(
            ".tmp_wm_{}.pdf",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
        ));
        doc.save(&temp_output)?;
        drop(doc);
        if std::fs::rename(&temp_output, output).is_err() {
            std::fs::copy(&temp_output, output)?;
            let _ = std::fs::remove_file(&temp_output);
        }
    } else {
        doc.save(output)?;
        drop(doc);
    }

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    Ok(result)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatermarkZone {
    Top,
    Center,
    Bottom,
}

fn get_num(obj: &Object) -> Option<f64> {
    match obj {
        Object::Integer(n) => Some(*n as f64),
        Object::Real(f) => Some(*f as f64),
        _ => None,
    }
}

fn is_diagonal_matrix(operands: &[Object]) -> bool {
    if operands.len() < 4 {
        return false;
    }
    let a = match get_num(&operands[0]) { Some(v) => v, None => return false };
    let b = match get_num(&operands[1]) { Some(v) => v, None => return false };
    let c = match get_num(&operands[2]) { Some(v) => v, None => return false };
    let d = match get_num(&operands[3]) { Some(v) => v, None => return false };

    let abs_a = a.abs();
    let abs_b = b.abs();
    let abs_c = c.abs();
    let abs_d = d.abs();

    // Diagonal matrix: b and c non-zero (> 0.05) and either a or d non-zero (> 0.05)
    abs_b > 0.05 && abs_c > 0.05 && (abs_a > 0.05 || abs_d > 0.05)
}

fn is_top_watermark_text(s: &str) -> bool {
    let lower = s.to_lowercase();
    const TOP_KEYWORDS: &[&str] = &[
        "aosdestek",
        "anadolu.edu.tr",
        "sisteminde",
        "bilgilendirme",
        "duyuru",
        "öğrenciye özel",
        "ogrenciye ozel",
        "http://",
        "https://",
        "www.",
        ".edu.tr",
        "kullanım kılavuzu",
        "kullanim kilavuzu",
    ];
    for kw in TOP_KEYWORDS {
        if lower.contains(kw) {
            return true;
        }
    }
    false
}

fn is_bottom_watermark_text(s: &str) -> bool {
    let lower = s.to_lowercase();
    const BOTTOM_KEYWORDS: &[&str] = &[
        "her hakkı saklıdır",
        "her hakki saklidir",
        "yazılı izn",
        "yazili izn",
        "kopya edil",
        "çoğaltıl",
        "cogaltil",
        "cezai sorumluluk",
        "cezai sorumluluğu",
        "cezai sorumlulugu",
        "hukuki ve cezai",
        "telif hakk",
        "izinsiz",
        "yayımlanamaz",
        "yayimlanamaz",
        "kopyalanamaz",
        "başka bir amaçla kullanılamaz",
        "baska bir amacla kullanilamaz",
    ];
    for kw in BOTTOM_KEYWORDS {
        if lower.contains(kw) {
            return true;
        }
    }
    false
}

fn contains_general_watermark_keyword(s: &str) -> bool {
    let lower = s.to_lowercase();
    const STRONG_KEYWORDS: &[&str] = &[
        "watermark",
        "confidential",
        "kopyalanamaz",
        "filigran",
        "do not copy",
        "evaluation",
    ];
    for kw in STRONG_KEYWORDS {
        if lower.contains(kw) {
            return true;
        }
    }
    let trimmed = lower.trim();
    trimmed == "gizli"
        || trimmed == "taslak"
        || trimmed == "örnek"
        || trimmed == "ornek"
        || trimmed == "deneme"
        || trimmed == "draft"
        || trimmed == "sample"
        || trimmed == "specimen"
        || trimmed == "preview"
}

fn contains_target_text(s: &str, target: &str) -> bool {
    let target_clean = target.trim();
    if target_clean.is_empty() {
        return false;
    }
    let s_lower = s.to_lowercase();
    let target_lower = target_clean.to_lowercase();
    if s_lower.contains(&target_lower) {
        return true;
    }
    let s_norm = s_lower.replace('ı', "i");
    let t_norm = target_lower.replace('ı', "i");
    s_norm.contains(&t_norm)
}

/// A content operation together with the text it shows when that text is only
/// readable through the font's ToUnicode map (composite fonts store glyph ids).
///
/// The decoded text is used for explicit user targets only. The keyword
/// heuristics keep looking at raw strings, so automatic cleaning does not
/// start to delete ordinary paragraphs of documents with embedded fonts.
#[derive(Debug, Clone)]
struct TextOp {
    op: Operation,
    decoded: Option<String>,
}

impl Deref for TextOp {
    type Target = Operation;

    fn deref(&self) -> &Operation {
        &self.op
    }
}

impl From<Operation> for TextOp {
    fn from(op: Operation) -> Self {
        Self { op, decoded: None }
    }
}

/// Decodes glyph strings, tracking the current font across `q`/`Q`.
struct GlyphDecoder<'a> {
    fonts: HashMap<Vec<u8>, Encoding<'a>>,
    current: Option<Vec<u8>>,
    saved: Vec<Option<Vec<u8>>>,
}

impl<'a> GlyphDecoder<'a> {
    /// Loads the composite fonts of a page.
    fn for_page(doc: &'a Document, page_id: ObjectId) -> Self {
        let mut fonts = HashMap::new();
        let page_fonts = page_resources(doc, page_id).and_then(|res| res.child(doc, b"Font"));
        for (name, value) in page_fonts.iter().filter_map(|loc| loc.get(doc)).flat_map(|d| d.iter()) {
            let Some(font) = doc.dereference(value).ok().and_then(|(_, v)| v.as_dict().ok()) else {
                continue;
            };
            let composite = font.get(b"Subtype").and_then(Object::as_name).is_ok_and(|n| n == b"Type0");
            if composite {
                if let Ok(encoding @ Encoding::UnicodeMapEncoding(_)) = font.get_font_encoding(doc) {
                    fonts.insert(name.clone(), encoding);
                }
            }
        }
        Self { fonts, current: None, saved: Vec::new() }
    }

    fn read(&mut self, op: Operation) -> TextOp {
        match op.operator.as_str() {
            "q" => self.saved.push(self.current.clone()),
            "Q" => self.current = self.saved.pop().unwrap_or_default(),
            "Tf" => {
                self.current = op.operands.first().and_then(|v| v.as_name().ok()).map(<[u8]>::to_vec)
            }
            _ => {}
        }
        let encoding = self.current.as_ref().and_then(|name| self.fonts.get(name));
        let decoded = encoding.and_then(|encoding| {
            let shown = match op.operator.as_str() {
                "Tj" | "'" | "TJ" => op.operands.first()?,
                "\"" => op.operands.get(2)?,
                _ => return None,
            };
            let strings: Vec<&[u8]> = match shown {
                Object::Array(items) => items.iter().filter_map(|v| v.as_str().ok()).collect(),
                value => value.as_str().into_iter().collect(),
            };
            let glyphs = strings.concat();
            Document::decode_text(encoding, &glyphs).ok()
        });
        TextOp { op, decoded }
    }
}

/// Whether text readable only through ToUnicode maps contains the target.
fn decoded_text_matches(ops: &[TextOp], target: Option<&str>) -> bool {
    let Some(target) = target else { return false };
    let shown: Vec<&str> = ops.iter().filter_map(|op| op.decoded.as_deref()).collect();
    contains_target_text(&shown.join(" "), target) || contains_target_text(&shown.concat(), target)
}

fn extract_text_from_op(op: &Operation) -> String {
    let mut text = String::new();
    match op.operator.as_str() {
        "Tj" | "'" => {
            if let Some(Object::String(bytes, _)) = op.operands.first() {
                text.push_str(&String::from_utf8_lossy(bytes));
            }
        }
        "\"" => {
            if let Some(Object::String(bytes, _)) = op.operands.get(2) {
                text.push_str(&String::from_utf8_lossy(bytes));
            }
        }
        "TJ" => {
            if let Some(Object::Array(items)) = op.operands.first() {
                for item in items {
                    if let Object::String(bytes, _) = item {
                        text.push_str(&String::from_utf8_lossy(bytes));
                    }
                }
            }
        }
        _ => {}
    }
    text
}

fn extract_block_y_coord(ops: &[Operation]) -> Option<f64> {
    let mut cm_y: Option<f64> = None;
    let mut tm_y: Option<f64> = None;
    let mut td_y: Option<f64> = None;

    for op in ops {
        match op.operator.as_str() {
            "cm" => {
                if op.operands.len() >= 6 {
                    if let Some(y) = get_num(&op.operands[5]) {
                        cm_y = Some(y);
                    }
                }
            }
            "Tm" => {
                if op.operands.len() >= 6 {
                    if let Some(y) = get_num(&op.operands[5]) {
                        tm_y = Some(y);
                    }
                }
            }
            "Td" | "TD" => {
                if op.operands.len() >= 2 {
                    if let Some(y) = get_num(&op.operands[1]) {
                        td_y = Some(y);
                    }
                }
            }
            _ => {}
        }
    }

    match (cm_y, tm_y, td_y) {
        (Some(cy), Some(ty), _) => Some(cy + ty),
        (Some(cy), None, Some(dy)) => Some(cy + dy),
        (Some(cy), None, None) => Some(cy),
        (None, Some(ty), _) => Some(ty),
        (None, None, Some(dy)) => Some(dy),
        (None, None, None) => None,
    }
}

fn determine_block_zone(
    ops: &[Operation],
    y0: f64,
    height: f64,
    extracted_text: &str,
) -> WatermarkZone {
    // 1. Diagonal matrices are always Center
    for op in ops {
        if matches!(op.operator.as_str(), "cm" | "Tm") && is_diagonal_matrix(&op.operands) {
            return WatermarkZone::Center;
        }
    }

    // 2. Check position from coordinates if height > 0
    if height > 0.0 {
        if let Some(y) = extract_block_y_coord(ops) {
            let rel_y = (y - y0) / height;
            if rel_y >= 0.82 {
                return WatermarkZone::Top;
            } else if rel_y <= 0.16 {
                return WatermarkZone::Bottom;
            } else {
                return WatermarkZone::Center;
            }
        }
    }

    // 3. Fallback to keyword heuristics if no coordinate was extractable
    if is_top_watermark_text(extracted_text) {
        WatermarkZone::Top
    } else if is_bottom_watermark_text(extracted_text) {
        WatermarkZone::Bottom
    } else {
        WatermarkZone::Center
    }
}

fn should_remove_watermark_block(
    ops: &[Operation],
    deleted_xobjects: &[Vec<u8>],
    target: Option<&str>,
    y0: f64,
    height: f64,
    zones: &WatermarkZones,
) -> bool {
    let mut has_diagonal = false;
    let mut has_general_wm_kw = false;
    let mut has_top_wm_kw = false;
    let mut has_bottom_wm_kw = false;
    let mut has_target_match = false;
    let mut has_deleted_xobj = false;
    let mut has_artifact_tag = false;
    let mut has_transparency_gs = false;
    let mut text_op_count = 0;
    let mut all_extracted_text = String::new();

    for op in ops {
        match op.operator.as_str() {
            "cm" | "Tm" => {
                if is_diagonal_matrix(&op.operands) {
                    has_diagonal = true;
                }
            }
            "Tj" | "TJ" | "'" | "\"" => {
                text_op_count += 1;
                let txt = extract_text_from_op(op);
                if !txt.is_empty() {
                    if let Some(t) = target {
                        if contains_target_text(&txt, t) {
                            has_target_match = true;
                        }
                    }
                    if contains_general_watermark_keyword(&txt) {
                        has_general_wm_kw = true;
                    }
                    if is_top_watermark_text(&txt) {
                        has_top_wm_kw = true;
                    }
                    if is_bottom_watermark_text(&txt) {
                        has_bottom_wm_kw = true;
                    }
                    all_extracted_text.push_str(&txt);
                    all_extracted_text.push(' ');
                }
            }
            "Do" => {
                if let Some(Object::Name(name)) = op.operands.first() {
                    if deleted_xobjects.contains(name) {
                        has_deleted_xobj = true;
                    }
                    let name_str = String::from_utf8_lossy(name).to_lowercase();
                    if name_str.contains("watermark") || name_str.contains("filigran") || name_str.contains("stamp") {
                        has_deleted_xobj = true;
                    }
                }
            }
            "gs" => {
                has_transparency_gs = true;
            }
            "BDC" | "BMC" => {
                if let Some(Object::Name(tag)) = op.operands.first() {
                    let tag_str = String::from_utf8_lossy(tag).to_lowercase();
                    if tag_str.contains("artifact") || tag_str.contains("watermark") {
                        has_artifact_tag = true;
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(t) = target {
        if contains_target_text(&all_extracted_text, t) {
            has_target_match = true;
        }
    }
    if contains_general_watermark_keyword(&all_extracted_text) {
        has_general_wm_kw = true;
    }
    if is_top_watermark_text(&all_extracted_text) {
        has_top_wm_kw = true;
    }
    if is_bottom_watermark_text(&all_extracted_text) {
        has_bottom_wm_kw = true;
    }

    let is_wm = has_target_match
        || has_deleted_xobj
        || has_artifact_tag
        || (has_diagonal && text_op_count > 0)
        || (has_general_wm_kw && text_op_count > 0)
        || (has_top_wm_kw && text_op_count > 0)
        || (has_bottom_wm_kw && text_op_count > 0)
        || (has_transparency_gs && has_diagonal && text_op_count > 0 && text_op_count <= 4);

    if !is_wm {
        return false;
    }

    let zone = determine_block_zone(ops, y0, height, &all_extracted_text);
    match zone {
        WatermarkZone::Top => zones.top,
        WatermarkZone::Center => zones.center,
        WatermarkZone::Bottom => zones.bottom,
    }
}

#[derive(Debug, Clone)]
struct TextChunk {
    ops: Vec<TextOp>,
    is_diagonal: bool,
    y: Option<f64>,
    text: String,
    has_text: bool,
}

fn determine_chunk_zone(
    is_diagonal: bool,
    y: Option<f64>,
    current_cm_y: f64,
    y0: f64,
    height: f64,
    text: &str,
) -> WatermarkZone {
    if is_diagonal {
        return WatermarkZone::Center;
    }
    if is_top_watermark_text(text) {
        return WatermarkZone::Top;
    }
    if is_bottom_watermark_text(text) {
        return WatermarkZone::Bottom;
    }
    if height > 0.0 {
        if let Some(y_val) = y {
            let eff_y = y_val + current_cm_y;
            let rel_y = (eff_y - y0) / height;
            if rel_y >= 0.80 {
                return WatermarkZone::Top;
            } else if rel_y <= 0.18 {
                return WatermarkZone::Bottom;
            } else {
                return WatermarkZone::Center;
            }
        }
    }
    WatermarkZone::Center
}

fn is_chunk_watermark(
    is_wm_context: bool,
    is_diagonal: bool,
    text: &str,
    target: Option<&str>,
) -> bool {
    if is_wm_context {
        return true;
    }
    if is_diagonal {
        return true;
    }
    if let Some(t) = target {
        if contains_target_text(text, t) {
            return true;
        }
    }
    if contains_general_watermark_keyword(text)
        || is_top_watermark_text(text)
        || is_bottom_watermark_text(text)
    {
        return true;
    }
    false
}

fn is_page_number_pattern(s: &str) -> bool {
    let lower = s.to_lowercase();
    let trimmed = lower.trim();
    if trimmed.is_empty() {
        return false;
    }

    // Pure digits: "1", "2", "42"
    if trimmed.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }

    // Enclosed digits: "- 1 -", "— 1 —", "[1]", "(1)", "/ 1 /", "• 1 •"
    let stripped = trimmed
        .trim_matches(|c: char| {
            c == '-' || c == '—' || c == '–' || c == '[' || c == ']' || c == '(' || c == ')' || c == '/' || c == '•' || c == ' '
        })
        .trim();
    if !stripped.is_empty() && stripped.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }

    // "1 / 8", "1/8", "1 | 8", "1 of 8"
    if let Some((left, right)) = trimmed.split_once('/') {
        if left.trim().chars().all(|c| c.is_ascii_digit()) && right.trim().chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if let Some((left, right)) = trimmed.split_once('|') {
        if left.trim().chars().all(|c| c.is_ascii_digit()) && right.trim().chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }
    if let Some((left, right)) = trimmed.split_once(" of ") {
        if left.trim().chars().all(|c| c.is_ascii_digit()) && right.trim().chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }

    // "Sayfa 1", "Sayfa 1 / 8", "Page 1", "Page 1 of 8"
    if trimmed.starts_with("sayfa") || trimmed.starts_with("page") || trimmed.starts_with("seite") {
        let after_prefix = trimmed
            .trim_start_matches("sayfa")
            .trim_start_matches("page")
            .trim_start_matches("seite")
            .trim_matches(|c: char| c == ':' || c == '.' || c == ' ')
            .trim();
        if !after_prefix.is_empty() {
            if after_prefix.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
            if let Some((left, right)) = after_prefix.split_once('/') {
                if left.trim().chars().all(|c| c.is_ascii_digit()) && right.trim().chars().all(|c| c.is_ascii_digit()) {
                    return true;
                }
            }
        }
    }

    false
}

fn is_page_number_chunk(
    chunk: &TextChunk,
    current_cm_y: f64,
    y0: f64,
    height: f64,
) -> bool {
    // 1. If chunk uses /PK_Font and is in footer area, it is definitely a PDFKit page number
    let uses_pk_font = chunk.ops.iter().any(|op| {
        op.operator == "Tf" && op.operands.iter().any(|arg| match arg {
            Object::Name(n) => n == b"PK_Font",
            _ => false,
        })
    });

    let eff_y = match chunk.y {
        Some(y) => y + current_cm_y,
        None => return uses_pk_font,
    };
    let rel_y = if height > 0.0 { (eff_y - y0) / height } else { 0.5 };

    if uses_pk_font && (rel_y <= 0.15 || (eff_y - y0) <= 90.0) {
        return true;
    }

    // Must be in bottom footer region (bottom 10% or within 65 pt of page bottom)
    if rel_y > 0.10 && (eff_y - y0) > 65.0 {
        return false;
    }

    // 2. Extract total bytes and text
    let mut total_bytes = 0;
    let mut op_text = String::new();
    for op in &chunk.ops {
        match op.operator.as_str() {
            "Tj" | "'" | "\"" => {
                if let Some(Object::String(bytes, _)) = op.operands.first() {
                    total_bytes += bytes.len();
                }
                let t = extract_text_from_op(op);
                op_text.push_str(&t);
            }
            "TJ" => {
                if let Some(Object::Array(arr)) = op.operands.first() {
                    for item in arr {
                        if let Object::String(bytes, _) = item {
                            total_bytes += bytes.len();
                        }
                    }
                }
                let t = extract_text_from_op(op);
                op_text.push_str(&t);
            }
            _ => {}
        }
    }

    let trimmed = op_text.trim();

    // Standard pattern matching for page numbers (e.g. "1", "2", "1 / 8", "- 1 -", "Sayfa 1")
    if !trimmed.is_empty() && is_page_number_pattern(trimmed) {
        return true;
    }

    // Subset font heuristic: in the footer (bottom 8% or <= 55 pt),
    // any isolated text chunk with 1 to 4 glyphs (<= 6 bytes) is a page number.
    // (Legal notices/questions are much longer, >= 30-300 bytes).
    if total_bytes > 0 && total_bytes <= 6 && (rel_y <= 0.08 || (eff_y - y0) <= 55.0) {
        return true;
    }

    false
}

fn clean_bt_block(
    bt_ops: &[TextOp],
    is_wm_context: bool,
    target: Option<&str>,
    y0: f64,
    height: f64,
    zones: &WatermarkZones,
    current_cm_y: f64,
    clean_page_numbers: bool,
) -> (Option<Vec<TextOp>>, bool) {
    if bt_ops.len() < 2
        || bt_ops.first().map(|o| o.operator.as_str()) != Some("BT")
        || bt_ops.last().map(|o| o.operator.as_str()) != Some("ET")
    {
        return (Some(bt_ops.to_vec()), false);
    }

    let mut initial_setup_ops: Vec<TextOp> = Vec::new();
    let mut chunks: Vec<TextChunk> = Vec::new();

    let mut cur_ops: Vec<TextOp> = Vec::new();
    let mut cur_is_diag = false;
    let mut cur_y: Option<f64> = None;
    let mut cur_text = String::new();
    let mut cur_has_text = false;

    let inner_ops = &bt_ops[1..bt_ops.len() - 1];

    for op in inner_ops {
        match op.operator.as_str() {
            "Tm" => {
                let is_diag = is_diagonal_matrix(&op.operands);
                let y_val = if op.operands.len() >= 6 {
                    get_num(&op.operands[5])
                } else {
                    None
                };

                if cur_has_text {
                    chunks.push(TextChunk {
                        ops: cur_ops,
                        is_diagonal: cur_is_diag,
                        y: cur_y,
                        text: cur_text,
                        has_text: true,
                    });
                    cur_ops = vec![op.clone()];
                    cur_is_diag = is_diag;
                    cur_y = y_val;
                    cur_text = String::new();
                    cur_has_text = false;
                } else {
                    cur_ops.push(op.clone());
                    cur_is_diag = is_diag;
                    if y_val.is_some() {
                        cur_y = y_val;
                    }
                }
            }
            "Td" | "TD" => {
                let dy = op.operands.get(1).and_then(get_num).unwrap_or(0.0);
                if cur_has_text {
                    chunks.push(TextChunk {
                        ops: cur_ops,
                        is_diagonal: cur_is_diag,
                        y: cur_y,
                        text: cur_text,
                        has_text: true,
                    });
                    cur_ops = vec![op.clone()];
                    cur_is_diag = false;
                    cur_y = Some(cur_y.unwrap_or(0.0) + dy);
                    cur_text = String::new();
                    cur_has_text = false;
                } else {
                    cur_ops.push(op.clone());
                    cur_y = Some(cur_y.unwrap_or(0.0) + dy);
                }
            }
            "T*" => {
                if cur_has_text {
                    chunks.push(TextChunk {
                        ops: cur_ops,
                        is_diagonal: cur_is_diag,
                        y: cur_y,
                        text: cur_text,
                        has_text: true,
                    });
                    cur_ops = vec![op.clone()];
                    cur_is_diag = false;
                    cur_text = String::new();
                    cur_has_text = false;
                } else {
                    cur_ops.push(op.clone());
                }
            }
            "Tj" | "TJ" | "'" | "\"" => {
                let txt = extract_text_from_op(op);
                if !txt.is_empty() {
                    cur_text.push_str(&txt);
                    cur_text.push(' ');
                }
                cur_ops.push(op.clone());
                cur_has_text = true;
            }
            _ => {
                if cur_has_text || !cur_ops.is_empty() {
                    cur_ops.push(op.clone());
                } else {
                    initial_setup_ops.push(op.clone());
                }
            }
        }
    }

    if !cur_ops.is_empty() {
        chunks.push(TextChunk {
            ops: cur_ops,
            is_diagonal: cur_is_diag,
            y: cur_y,
            text: cur_text,
            has_text: cur_has_text,
        });
    }

    let mut kept_chunks: Vec<TextChunk> = Vec::new();
    let mut any_removed = false;

    for chunk in chunks {
        if !chunk.has_text {
            kept_chunks.push(chunk);
            continue;
        }

        // Clean existing page number if requested or if footer zone is targeted
        if (clean_page_numbers || zones.bottom) && is_page_number_chunk(&chunk, current_cm_y, y0, height) {
            any_removed = true;
            continue;
        }

        let is_wm = is_chunk_watermark(is_wm_context, chunk.is_diagonal, &chunk.text, target)
            || decoded_text_matches(&chunk.ops, target);
        if !is_wm {
            kept_chunks.push(chunk);
            continue;
        }

        let zone = determine_chunk_zone(chunk.is_diagonal, chunk.y, current_cm_y, y0, height, &chunk.text);
        let should_remove = match zone {
            WatermarkZone::Top => zones.top,
            WatermarkZone::Center => zones.center,
            WatermarkZone::Bottom => zones.bottom,
        };

        if should_remove {
            any_removed = true;
        } else {
            kept_chunks.push(chunk);
        }
    }

    let has_any_remaining_text = kept_chunks.iter().any(|c| c.has_text);
    if !any_removed {
        // Also covers blocks without text: they may set the font for later ones.
        (Some(bt_ops.to_vec()), false)
    } else if !has_any_remaining_text {
        (None, true)
    } else {
        let mut new_ops = Vec::new();
        new_ops.push(Operation::new("BT", vec![]).into());
        new_ops.extend(initial_setup_ops);
        for chunk in kept_chunks {
            new_ops.extend(chunk.ops);
        }
        new_ops.push(Operation::new("ET", vec![]).into());
        (Some(new_ops), true)
    }
}

fn is_block_watermark_context(
    ops: &[TextOp],
    deleted_xobjects: &[Vec<u8>],
    target: Option<&str>,
) -> bool {
    let mut text_count = 0;
    let mut has_diagonal = false;
    let mut has_transparency = false;
    let mut has_wm_marker = false;
    let mut all_extracted_text = String::new();

    for op in ops {
        match op.operator.as_str() {
            "cm" | "Tm" => {
                if is_diagonal_matrix(&op.operands) {
                    has_diagonal = true;
                }
            }
            "gs" => {
                has_transparency = true;
            }
            "BDC" | "BMC" => {
                for operand in &op.operands {
                    if let Object::Name(tag) = operand {
                        let tag_str = String::from_utf8_lossy(tag).to_lowercase();
                        if tag_str.contains("artifact")
                            || tag_str.contains("watermark")
                            || tag_str.contains("filigran")
                            || tag_str.contains("xi")
                            || tag_str.contains("oc")
                        {
                            has_wm_marker = true;
                        }
                    }
                }
            }
            "Do" => {
                if let Some(Object::Name(name)) = op.operands.first() {
                    if deleted_xobjects.contains(name) {
                        return true;
                    }
                    let name_str = String::from_utf8_lossy(name).to_lowercase();
                    if name_str.contains("watermark")
                        || name_str.contains("filigran")
                        || name_str.contains("stamp")
                    {
                        return true;
                    }
                }
            }
            "Tj" | "TJ" | "'" | "\"" => {
                text_count += 1;
                let txt = extract_text_from_op(op);
                if !txt.is_empty() {
                    all_extracted_text.push_str(&txt);
                    all_extracted_text.push(' ');
                }
            }
            _ => {}
        }
    }

    if let Some(t) = target {
        if contains_target_text(&all_extracted_text, t) {
            return true;
        }
    }
    if contains_general_watermark_keyword(&all_extracted_text)
        || is_top_watermark_text(&all_extracted_text)
        || is_bottom_watermark_text(&all_extracted_text)
    {
        return true;
    }

    has_wm_marker || (has_diagonal && text_count > 0 && text_count <= 50) || (has_transparency && has_diagonal)
}

fn has_printable_content(ops: &[TextOp]) -> bool {
    for op in ops {
        match op.operator.as_str() {
            "Tj" | "TJ" | "'" | "\"" => return true,
            "Do" => return true,
            "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" | "sh" => return true,
            _ => {}
        }
    }
    false
}

fn clean_operations(
    ops: Vec<TextOp>,
    deleted_xobjects: &[Vec<u8>],
    target: Option<&str>,
    y0: f64,
    height: f64,
    zones: &WatermarkZones,
    clean_page_numbers: bool,
) -> (Vec<TextOp>, bool) {
    let mut modified = false;
    let mut result = Vec::with_capacity(ops.len());
    let mut i = 0;

    while i < ops.len() {
        // 1. Check for 'q' block
        if ops[i].operator == "q" {
            let mut depth = 1;
            let mut j = i + 1;
            let mut found_q = false;
            while j < ops.len() {
                if ops[j].operator == "q" {
                    depth += 1;
                } else if ops[j].operator == "Q" {
                    depth -= 1;
                    if depth == 0 {
                        found_q = true;
                        break;
                    }
                }
                j += 1;
            }

            if found_q {
                let block_ops = &ops[i..=j];
                let is_wm_context = is_block_watermark_context(block_ops, deleted_xobjects, target);

                if is_wm_context || clean_page_numbers || decoded_text_matches(block_ops, target) {
                    let text_count = block_ops
                        .iter()
                        .filter(|o| matches!(o.operator.as_str(), "Tj" | "TJ" | "'" | "\""))
                        .count();

                    // If all zones enabled, and text_count <= 50, drop the entire block (only when removing watermarks)
                    if is_wm_context && !clean_page_numbers && zones.all() && text_count <= 50 {
                        modified = true;
                        i = j + 1;
                        continue;
                    }

                    // Perform intra-block line/segment filtering
                    let mut new_block_ops = Vec::new();
                    let mut block_modified = false;
                    let mut current_cm_y = 0.0;
                    let mut k = 0;

                    while k < block_ops.len() {
                        if block_ops[k].operator == "cm" && block_ops[k].operands.len() >= 6 {
                            if let Some(cy) = get_num(&block_ops[k].operands[5]) {
                                current_cm_y += cy;
                            }
                            new_block_ops.push(block_ops[k].clone());
                            k += 1;
                        } else if block_ops[k].operator == "BT" {
                            let mut m = k + 1;
                            let mut found_et = false;
                            while m < block_ops.len() {
                                if block_ops[m].operator == "ET" {
                                    found_et = true;
                                    break;
                                }
                                m += 1;
                            }
                            if found_et {
                                let bt_slice = &block_ops[k..=m];
                                let (cleaned_bt, was_cleaned) = clean_bt_block(
                                    bt_slice,
                                    is_wm_context,
                                    target,
                                    y0,
                                    height,
                                    zones,
                                    current_cm_y,
                                    clean_page_numbers,
                                );
                                if was_cleaned {
                                    block_modified = true;
                                }
                                if let Some(c_bt) = cleaned_bt {
                                    new_block_ops.extend(c_bt);
                                }
                                k = m + 1;
                            } else {
                                new_block_ops.push(block_ops[k].clone());
                                k += 1;
                            }
                        } else if block_ops[k].operator == "Do" {
                            let mut drop_do = false;
                            if let Some(Object::Name(name)) = block_ops[k].operands.first() {
                                if deleted_xobjects.contains(name) && zones.center {
                                    drop_do = true;
                                    block_modified = true;
                                }
                            }
                            if !drop_do {
                                new_block_ops.push(block_ops[k].clone());
                            }
                            k += 1;
                        } else {
                            new_block_ops.push(block_ops[k].clone());
                            k += 1;
                        }
                    }

                    if block_modified {
                        modified = true;
                        // If no printable content remains in the watermark q...Q block, drop it completely
                        if has_printable_content(&new_block_ops) {
                            result.extend(new_block_ops);
                        }
                        i = j + 1;
                        continue;
                    } else {
                        result.extend_from_slice(block_ops);
                        i = j + 1;
                        continue;
                    }
                }
            }
        }

        // 2. Check for 'BT ... ET' block outside q...Q
        if ops[i].operator == "BT" {
            let mut j = i + 1;
            let mut found_et = false;
            while j < ops.len() {
                if ops[j].operator == "ET" {
                    found_et = true;
                    break;
                }
                j += 1;
            }

            if found_et {
                let bt_slice = &ops[i..=j];
                let is_wm_context = is_block_watermark_context(bt_slice, deleted_xobjects, target);
                let text_count = bt_slice
                    .iter()
                    .filter(|o| matches!(o.operator.as_str(), "Tj" | "TJ" | "'" | "\""))
                    .count();

                if is_wm_context && !clean_page_numbers && zones.all() && text_count <= 50 {
                    modified = true;
                    i = j + 1;
                    continue;
                }

                let (cleaned_bt, was_cleaned) = clean_bt_block(
                    bt_slice,
                    is_wm_context,
                    target,
                    y0,
                    height,
                    zones,
                    0.0,
                    clean_page_numbers,
                );
                if was_cleaned {
                    modified = true;
                    if let Some(c_bt) = cleaned_bt {
                        result.extend(c_bt);
                    }
                    i = j + 1;
                    continue;
                } else {
                    result.extend_from_slice(bt_slice);
                    i = j + 1;
                    continue;
                }
            }
        }

        // 3. Check for standalone 'Do' calling deleted XObject
        if ops[i].operator == "Do" {
            if let Some(Object::Name(name)) = ops[i].operands.first() {
                if deleted_xobjects.contains(name) {
                    if zones.center {
                        modified = true;
                        i += 1;
                        continue;
                    }
                }
            }
        }

        result.push(ops[i].clone());
        i += 1;
    }

    (result, modified)
}

fn find_and_remove_watermark_xobjects(
    doc: &mut Document,
    page_id: ObjectId,
    target_text: Option<&str>,
    zones: &WatermarkZones,
) -> Vec<Vec<u8>> {
    let mut deleted_names: Vec<Vec<u8>> = Vec::new();

    let res_obj = doc.get_object(page_id).and_then(|o| o.as_dict())
        .ok()
        .and_then(|d| d.get(b"Resources").ok().cloned())
        .or_else(|| crate::pdfutil::inherited_value(doc, page_id, b"Resources"));

    let res_obj = match res_obj {
        Some(o) => o,
        None => return deleted_names,
    };

    let res_dict_id = match res_obj {
        Object::Reference(id) => Some(id),
        _ => None,
    };

    let mut xobjects_to_check: Vec<(Vec<u8>, ObjectId)> = Vec::new();

    let res_dict = if let Some(id) = res_dict_id {
        doc.get_object(id).ok().and_then(|o| o.as_dict().ok().cloned())
    } else if let Object::Dictionary(ref dict) = res_obj {
        Some(dict.clone())
    } else {
        None
    };

    if let Some(r_dict) = res_dict {
        if let Ok(xobj_entry) = r_dict.get(b"XObject") {
            let xobj_dict = match xobj_entry {
                Object::Reference(xid) => doc.get_object(*xid).ok().and_then(|o| o.as_dict().ok().cloned()),
                Object::Dictionary(ref d) => Some(d.clone()),
                _ => None,
            };

            if let Some(xd) = xobj_dict {
                for (name, val) in xd.iter() {
                    if let Object::Reference(xid) = val {
                        xobjects_to_check.push((name.clone(), *xid));
                    }
                }
            }
        }
    }

    let mut xobjs_to_delete: Vec<(Vec<u8>, ObjectId)> = Vec::new();

    for (name, xid) in xobjects_to_check {
        let is_wm = if let Ok(Object::Stream(ref stream)) = doc.get_object(xid) {
            let mut matches_wm = false;

            if let Ok(subtype) = stream.dict.get(b"Subtype").and_then(|s| s.as_name()) {
                if subtype == b"Watermark" {
                    matches_wm = true;
                }
            }

            if !matches_wm && stream.dict.get(b"PieceInfo").is_ok() {
                if let Ok(piece) = stream.dict.get(b"PieceInfo") {
                    let piece_str = format!("{:?}", piece);
                    if piece_str.contains("Watermark") || piece_str.contains("ADBE") {
                        matches_wm = true;
                    }
                }
            }

            if !matches_wm {
                let name_str = String::from_utf8_lossy(&name).to_lowercase();
                if name_str.contains("watermark") || name_str.contains("filigran") || name_str.contains("stamp") || name_str.contains("wm") {
                    matches_wm = true;
                }
            }

            if !matches_wm {
                let decompressed = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
                if let Ok(c) = Content::decode(&decompressed) {
                    if should_remove_watermark_block(&c.operations, &[], target_text, 0.0, 792.0, zones) {
                        matches_wm = true;
                    }
                }
            }

            matches_wm
        } else {
            false
        };

        if is_wm && zones.center {
            deleted_names.push(name.clone());
            xobjs_to_delete.push((name, xid));
        }
    }

    for (name, xid) in xobjs_to_delete {
        if let Some(r_id) = res_dict_id {
            if let Ok(res_mut) = doc.get_object_mut(r_id).and_then(|o| o.as_dict_mut()) {
                if let Ok(xobj_val) = res_mut.get_mut(b"XObject") {
                    match xobj_val {
                        Object::Dictionary(ref mut xd) => {
                            xd.remove(&name);
                        }
                        Object::Reference(xid_ref) => {
                            let xid_ref = *xid_ref;
                            if let Ok(xd_mut) = doc.get_object_mut(xid_ref).and_then(|o| o.as_dict_mut()) {
                                xd_mut.remove(&name);
                            }
                        }
                        _ => {}
                    }
                }
            }
        } else if let Ok(page_dict_mut) = doc.get_object_mut(page_id).and_then(|o| o.as_dict_mut()) {
            if let Ok(res_val) = page_dict_mut.get_mut(b"Resources") {
                if let Object::Dictionary(ref mut res_dict) = res_val {
                    if let Ok(xobj_val) = res_dict.get_mut(b"XObject") {
                        match xobj_val {
                            Object::Dictionary(ref mut xd) => {
                                xd.remove(&name);
                            }
                            Object::Reference(xid_ref) => {
                                let xid_ref = *xid_ref;
                                if let Ok(xd_mut) = doc.get_object_mut(xid_ref).and_then(|o| o.as_dict_mut()) {
                                    xd_mut.remove(&name);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        doc.delete_object(xid);
    }

    deleted_names
}

fn clean_page_watermarks(
    doc: &mut Document,
    page_id: ObjectId,
    target_text: Option<&str>,
    zones: &WatermarkZones,
) -> Result<(), PdfError> {
    let mbox = media_box(doc, page_id);
    let y0 = mbox[1].min(mbox[3]);
    let height = (mbox[3] - mbox[1]).abs();
    let height = if height > 0.0 { height } else { 792.0 };

    // 0. Clean Page /PieceInfo & /ADBE_CompoundType (only when center/global watermarks enabled)
    if zones.center {
        if let Ok(page_dict) = doc.get_object_mut(page_id).and_then(|o| o.as_dict_mut()) {
            if page_dict.get(b"PieceInfo").is_ok() {
                page_dict.remove(b"PieceInfo");
            }
            if page_dict.get(b"ADBE_CompoundType").is_ok() {
                page_dict.remove(b"ADBE_CompoundType");
            }
        }
    }

    // 1. Clean Annotations (/Annots)
    let annot_ids: Vec<ObjectId> = if let Ok(page_dict) = doc.get_object(page_id).and_then(|o| o.as_dict()) {
        if let Ok(annots) = page_dict.get(b"Annots") {
            if let Object::Array(ref arr) = annots {
                arr.iter().filter_map(|item| match item {
                    Object::Reference(id) => Some(*id),
                    _ => None,
                }).collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let mut del_annots: Vec<ObjectId> = Vec::new();
    for annot_id in annot_ids {
        if let Ok(annot_dict) = doc.get_object(annot_id).and_then(|o| o.as_dict()) {
            let mut remove_this = false;
            let mut annot_zone = WatermarkZone::Center;

            if let Ok(rect) = annot_dict.get(b"Rect").and_then(|r| r.as_array()) {
                if rect.len() >= 4 {
                    if let Some(ay) = get_num(&rect[1]) {
                        let rel_y = (ay - y0) / height;
                        if rel_y >= 0.82 {
                            annot_zone = WatermarkZone::Top;
                        } else if rel_y <= 0.16 {
                            annot_zone = WatermarkZone::Bottom;
                        }
                    }
                }
            }

            if let Ok(sub) = annot_dict.get(b"Subtype").and_then(|s| s.as_name()) {
                if sub == b"Watermark" {
                    remove_this = true;
                }
            }
            if !remove_this {
                if let Some(target) = target_text {
                    if let Ok(c) = annot_dict.get(b"Contents").and_then(|c| c.as_str()) {
                        if contains_target_text(&String::from_utf8_lossy(c), target) {
                            remove_this = true;
                        }
                    }
                } else if let Ok(c) = annot_dict.get(b"Contents").and_then(|c| c.as_str()) {
                    let c_str = String::from_utf8_lossy(c);
                    if contains_general_watermark_keyword(&c_str)
                        || is_top_watermark_text(&c_str)
                        || is_bottom_watermark_text(&c_str)
                    {
                        remove_this = true;
                    }
                }
            }

            if remove_this {
                let zone_enabled = match annot_zone {
                    WatermarkZone::Top => zones.top,
                    WatermarkZone::Center => zones.center,
                    WatermarkZone::Bottom => zones.bottom,
                };
                if zone_enabled {
                    del_annots.push(annot_id);
                }
            }
        }
    }

    if !del_annots.is_empty() {
        if let Ok(page_dict) = doc.get_object_mut(page_id).and_then(|o| o.as_dict_mut()) {
            if let Ok(annots) = page_dict.get_mut(b"Annots") {
                if let Object::Array(ref mut annot_vec) = annots {
                    annot_vec.retain(|item| match item {
                        Object::Reference(id) => !del_annots.contains(id),
                        _ => true,
                    });
                }
            }
        }
        for del_id in del_annots {
            doc.delete_object(del_id);
        }
    }

    // 2. Identify and remove Form XObject watermarks
    let deleted_xobjects = find_and_remove_watermark_xobjects(doc, page_id, target_text, zones);

    // 3. Identify /Contents streams
    let mut stream_ids: Vec<ObjectId> = Vec::new();
    let mut is_array_contents = false;

    if let Ok(page_dict) = doc.get_object(page_id).and_then(|o| o.as_dict()) {
        if let Ok(contents) = page_dict.get(b"Contents") {
            match contents {
                Object::Reference(id) => {
                    stream_ids.push(*id);
                }
                Object::Array(arr) => {
                    is_array_contents = true;
                    for item in arr {
                        if let Object::Reference(id) = item {
                            stream_ids.push(*id);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut deleted_streams: Vec<ObjectId> = Vec::new();

    // Glyph strings only need decoding when there is a target to look for.
    let parsed: Vec<(ObjectId, Vec<TextOp>)> = {
        let mut decoder = target_text.map(|_| GlyphDecoder::for_page(doc, page_id));
        let mut parsed = Vec::new();
        for stream_id in &stream_ids {
            let Ok(stream) = doc.get_object(*stream_id).and_then(|o| o.as_stream()) else { continue };
            let decompressed = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
            let Ok(content) = Content::decode(&decompressed) else { continue };
            let ops = content.operations.into_iter().map(|op| match decoder.as_mut() {
                Some(decoder) => decoder.read(op),
                None => op.into(),
            });
            parsed.push((*stream_id, ops.collect()));
        }
        parsed
    };

    for (stream_id, ops) in parsed {
        let (new_ops, modified) =
            clean_operations(ops, &deleted_xobjects, target_text, y0, height, zones, zones.bottom);
        if !modified {
            continue;
        }
        if new_ops.is_empty() && is_array_contents && stream_ids.len() > 1 {
            deleted_streams.push(stream_id);
        } else {
            replace_stream_operations(doc, stream_id, new_ops);
        }
    }

    // Remove deleted streams from page /Contents
    if !deleted_streams.is_empty() {
        if let Ok(page_dict) = doc.get_object_mut(page_id).and_then(|o| o.as_dict_mut()) {
            if let Ok(contents) = page_dict.get_mut(b"Contents") {
                if let Object::Array(ref mut arr) = contents {
                    arr.retain(|item| {
                        if let Object::Reference(id) = item {
                            !deleted_streams.contains(id)
                        } else {
                            true
                        }
                    });
                }
            }
        }
        for del_id in deleted_streams {
            doc.delete_object(del_id);
        }
    }

    Ok(())
}

/// Stores edited operations back into their content stream.
fn replace_stream_operations(doc: &mut Document, stream_id: ObjectId, ops: Vec<TextOp>) {
    let operations = ops.into_iter().map(|op| op.op).collect::<Vec<_>>();
    if let Ok(encoded) = (Content { operations }).encode() {
        if let Ok(stream) = doc.get_object_mut(stream_id).and_then(|o| o.as_stream_mut()) {
            stream.set_plain_content(encoded);
            let _ = stream.compress();
        }
    }
}

pub fn clean_page_numbers(doc: &mut Document, page_id: ObjectId) -> Result<(), PdfError> {
    let mbox = media_box(doc, page_id);
    let y0 = mbox[1].min(mbox[3]);
    let height = (mbox[3] - mbox[1]).abs();
    let height = if height > 0.0 { height } else { 792.0 };

    let mut stream_ids: Vec<ObjectId> = Vec::new();
    let mut is_array_contents = false;

    if let Ok(page_dict) = doc.get_object(page_id).and_then(|o| o.as_dict()) {
        if let Ok(contents) = page_dict.get(b"Contents") {
            match contents {
                Object::Reference(id) => {
                    stream_ids.push(*id);
                }
                Object::Array(arr) => {
                    is_array_contents = true;
                    for item in arr {
                        if let Object::Reference(id) = item {
                            stream_ids.push(*id);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let no_zones = WatermarkZones {
        top: false,
        center: false,
        bottom: false,
    };
    let empty_xobjs: Vec<Vec<u8>> = Vec::new();
    let mut deleted_streams: Vec<ObjectId> = Vec::new();

    for stream_id in &stream_ids {
        if let Ok(stream) = doc.get_object(*stream_id).and_then(|o| o.as_stream()) {
            let decompressed = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());

            if let Ok(content) = Content::decode(&decompressed) {
                let ops = content.operations.into_iter().map(TextOp::from).collect();
                let (new_ops, modified) = clean_operations(ops, &empty_xobjs, None, y0, height, &no_zones, true);
                if modified {
                    if new_ops.is_empty() && is_array_contents && stream_ids.len() > 1 {
                        deleted_streams.push(*stream_id);
                    } else {
                        replace_stream_operations(doc, *stream_id, new_ops);
                    }
                }
            }
        }
    }

    if !deleted_streams.is_empty() {
        if let Ok(page_dict) = doc.get_object_mut(page_id).and_then(|o| o.as_dict_mut()) {
            if let Ok(contents) = page_dict.get_mut(b"Contents") {
                if let Object::Array(ref mut arr) = contents {
                    arr.retain(|item| {
                        if let Object::Reference(id) = item {
                            !deleted_streams.contains(id)
                        } else {
                            true
                        }
                    });
                }
            }
        }
        for del_id in deleted_streams {
            doc.delete_object(del_id);
        }
    }

    Ok(())
}

pub fn clean_doc_page_numbers(doc: &mut Document) -> Result<(), PdfError> {
    let page_ids: Vec<ObjectId> = doc.page_iter().collect();
    for page_id in page_ids {
        clean_page_numbers(doc, page_id)?;
    }
    Ok(())
}

pub fn apply_page_numbers(
    input: &Path,
    output: &Path,
    font_size: f64,
    margin: f64,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    // 1. Clean existing page numbers from all pages first
    clean_doc_page_numbers(&mut doc)?;

    let page_ids: Vec<lopdf::ObjectId> = doc.page_iter().collect();
    if page_ids.is_empty() {
        return Err(PdfError::EmptyOutput);
    }
    let page_count = page_ids.len() as u32;

    // 2. Add the clean, primary PDFKit page number to each page
    for (index, page_id) in page_ids.into_iter().enumerate() {
        ensure_helvetica(&mut doc, page_id)?;
        let stream = page_number_stream(&mut doc, page_id, index as u32 + 1, page_count, font_size, margin)?;
        doc.add_page_contents(page_id, stream)?;
    }

    doc.compress();

    // Check if input and output point to the same file (safe atomic write)
    let is_same = input == output
        || std::fs::canonicalize(input).ok() == std::fs::canonicalize(output).ok();

    if is_same {
        let temp_output = output.with_file_name(format!(
            ".tmp_num_{}.pdf",
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
        ));
        doc.save(&temp_output)?;
        drop(doc);
        if std::fs::rename(&temp_output, output).is_err() {
            std::fs::copy(&temp_output, output)?;
            let _ = std::fs::remove_file(&temp_output);
        }
    } else {
        doc.save(output)?;
        drop(doc);
    }

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    Ok(result)
}

/// Stamps the watermark on every page. `font` is a parameter so the plain
/// Helvetica fallback for systems without a usable font can be tested.
fn apply_watermark(
    input: &Path,
    output: &Path,
    text: &str,
    font_size: f64,
    opacity: f64,
    font: Option<&TrueTypeInfo>,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    let page_ids: Vec<lopdf::ObjectId> = doc.page_iter().collect();
    if page_ids.is_empty() {
        return Err(PdfError::EmptyOutput);
    }
    let page_count = page_ids.len() as u32;

    let run = TextRun::new(&mut doc, font, text.chars())?;
    let state_id = opacity_state(&mut doc, opacity);
    for page_id in page_ids {
        let font_name = run.register(&mut doc, page_id)?;
        let state_name = add_page_resource(&mut doc, page_id, "ExtGState", GRAPHICS_STATE_NAME, state_id)?;

        // Center of the text (half its width, half the capital height) on the
        // center of the displayed page.
        let view = PageView::of(&doc, page_id);
        let (page_w, page_h) = view.size();
        let (s, c) = 45f64.to_radians().sin_cos();
        let (dx, dy) = (-run.width(text, font_size) / 2.0, -run.cap_height(font_size) / 2.0);
        let placed = [
            c,
            s,
            -s,
            c,
            page_w / 2.0 + dx * c - dy * s,
            page_h / 2.0 + dx * s + dy * c,
        ];
        let content = format!(
            "q\n/Artifact <</Type /Pagination /Subtype /Watermark>> BDC\n/{state_name} gs\n0.6 g\n\
             BT /{font_name} {font_size:.1} Tf\n{matrix} Tm\n{show}\nET\nEMC\nQ\n",
            matrix = matrix_operands(concat(placed, view.to_user_space()), 4),
            show = run.show(text),
        );
        append_isolated_content(&mut doc, page_id, &Dictionary::new(), &content)?;
    }

    doc.compress();
    doc.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    drop(doc);
    Ok(result)
}

/// Font used for the text PDFKit writes: an embedded Unicode subset, or the
/// base-14 Helvetica when no system font is available.
struct TextRun<'a> {
    font: Option<&'a TrueTypeInfo>,
    object: ObjectId,
}

impl<'a> TextRun<'a> {
    fn new(
        doc: &mut Document,
        font: Option<&'a TrueTypeInfo>,
        chars: impl Iterator<Item = char>,
    ) -> Result<Self, PdfError> {
        let object = match font {
            Some(font) => embed_unicode_font(doc, font, &chars.collect::<BTreeSet<char>>())?,
            None => helvetica_font(doc),
        };
        Ok(Self { font, object })
    }

    /// Makes the font available on a page and returns its resource name.
    fn register(&self, doc: &mut Document, page_id: ObjectId) -> Result<String, PdfError> {
        let name = if self.font.is_some() { UNICODE_FONT_NAME } else { PDFKIT_FONT_NAME };
        add_page_resource(doc, page_id, "Font", name, self.object)
    }

    fn show(&self, text: &str) -> String {
        match self.font {
            Some(font) => font.show_text(text),
            None => format!("({}) Tj", escape_pdf_text(text)),
        }
    }

    fn width(&self, text: &str, font_size: f64) -> f64 {
        match self.font {
            Some(font) => font.text_width(text, font_size),
            // Rough Helvetica advance estimate (~0.5 em per char)
            None => font_size * 0.5 * text.chars().count() as f64,
        }
    }

    fn cap_height(&self, font_size: f64) -> f64 {
        self.font.map_or(font_size * 0.718, |font| font.cap_height(font_size))
    }

    /// Top of the text box to the first baseline (canvas "top" baseline).
    fn baseline_offset(&self, font_size: f64) -> f64 {
        self.font.map_or(font_size * 0.776, |font| font.baseline_offset(font_size))
    }
}

/// Adds a graphics state with the given fill and stroke opacity.
fn opacity_state(doc: &mut Document, opacity: f64) -> ObjectId {
    let alpha = Object::Real(opacity.clamp(0.0, 1.0) as f32);
    doc.add_object(Dictionary::from_iter(vec![("ca", alpha.clone()), ("CA", alpha)]))
}

/// Formats matrix operands; `decimals` applies to the scaling part.
fn matrix_operands(matrix: Matrix, decimals: usize) -> String {
    let mut out = String::new();
    for value in &matrix[..4] {
        if value.abs() < 1e-9 {
            out.push_str("0 ");
        } else {
            out.push_str(&format!("{value:.decimals$} "));
        }
    }
    out.push_str(&format!("{:.2} {:.2}", matrix[4], matrix[5]));
    out
}

fn page_number_stream(
    doc: &mut Document,
    page_id: lopdf::ObjectId,
    number: u32,
    total: u32,
    font_size: f64,
    margin: f64,
) -> Result<Vec<u8>, PdfError> {
    let [x0, y0, x1, _] = media_box(doc, page_id);
    let label = format!("{number} / {total}");
    let est_width = font_size * 0.5 * label.len() as f64;
    let x = x0 + (x1 - x0) / 2.0 - est_width / 2.0;
    let y = y0 + margin;

    Ok(format!(
        "q\n0.35 g\nBT /PK_Font {size:.1} Tf\n{x:.1} {y:.1} Td\n({label}) Tj\nET\nQ\n",
        size = font_size,
        x = x,
        y = y,
        label = label,
    )
    .into_bytes())
}

pub fn apply_overlays(
    input: &Path,
    input_bytes: Option<&[u8]>,
    output: &Path,
    overlays: Vec<PageOverlay>,
    editor_data: Option<String>,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    if overlays.is_empty() && editor_data.is_none() {
        // Nothing to add: an exact copy.
        let same_file = input == output
            || std::fs::canonicalize(input).is_ok_and(|a| std::fs::canonicalize(output).is_ok_and(|b| a == b));
        let mut total_pages = 0;
        if let Some(bytes) = input_bytes {
            replace_file(output, |file| Ok(file.write_all(bytes)?))?;
            total_pages = Document::load_mem(bytes).map_or(0, |doc| doc.get_pages().len() as u32);
        } else if !same_file {
            let mut source = std::fs::File::open(input)?;
            replace_file(output, |file| Ok(std::io::copy(&mut source, file).map(|_| ())?))?;
        }
        return Ok(OpResult {
            outputs: vec![output.to_string_lossy().into_owned()],
            total_pages,
            total_size_bytes: std::fs::metadata(output)?.len(),
        });
    }

    let mut doc = if let Some(bytes) = input_bytes {
        load_pdf_bytes(bytes, None)?
    } else {
        load_pdf(input)?
    };

    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    // Strip previous PDFKit overlays so edits don't accumulate or ghost
    strip_pdfkit_overlays(&mut doc);

    let page_map = doc.get_pages();
    let total_pages = page_map.len() as u32;

    // Redactions first: the pages are emptied, and all data that belonged to
    // them is deleted from the document, before anything new is drawn.
    let mut redacted_pages = BTreeMap::new();
    for overlay in overlays.iter().filter(|o| o.replace_page_content) {
        // Never skip these silently: the user would believe the page is safe.
        let Some(&page_id) = page_map.get(&overlay.page) else {
            return Err(PdfError::PageOutOfBounds { page: overlay.page, page_count: total_pages });
        };
        if overlay.png_data.is_empty() {
            return Err(PdfError::Custom(format!(
                "Sayfa {} için sansür görüntüsü oluşturulamadı; dosya kaydedilmedi.",
                overlay.page
            )));
        }
        redacted_pages.insert(overlay.page, page_id);
    }
    let purge = if redacted_pages.is_empty() {
        None
    } else {
        Some(purge_pages(&mut doc, &redacted_pages)?)
    };
    for overlay in overlays.iter().filter(|o| o.replace_page_content) {
        let page_id = redacted_pages[&overlay.page];
        let content = overlay_image_content(&mut doc, page_id, overlay, REDACTION_IMAGE_NAME)?;
        // The flattened picture is the page now; it is not an editable overlay.
        let stream_id = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        doc.get_dictionary_mut(page_id)?.set("Contents", Object::Reference(stream_id));
    }

    let all_texts = || overlays.iter().flat_map(|o| &o.texts);
    let run = if all_texts().next().is_some() {
        let chars = all_texts().flat_map(|t| t.text.chars());
        Some(TextRun::new(&mut doc, system_font(), chars)?)
    } else {
        None
    };
    let mut created_stream_ids = Vec::new();
    for overlay in &overlays {
        let Some(&page_id) = page_map.get(&overlay.page) else {
            continue;
        };
        let mut content = String::new();
        if !overlay.replace_page_content && !overlay.png_data.is_empty() {
            content.push_str(&overlay_image_content(&mut doc, page_id, overlay, OVERLAY_IMAGE_NAME)?);
        }
        if let Some(run) = &run {
            content.push_str(&overlay_text_content(&mut doc, page_id, &overlay.texts, run)?);
        }
        if !content.is_empty() {
            let overlay_dict = Dictionary::from_iter(vec![
                ("PDFKit_Overlay", Object::Boolean(true)),
                (OVERLAY_PAGE, Object::Integer(i64::from(overlay.page))),
                (OVERLAY_VIEW, view_fingerprint(&doc, page_id)),
            ]);
            created_stream_ids.extend(append_isolated_content(&mut doc, page_id, &overlay_dict, &content)?);
        }
    }

    // An empty object without any overlay means that no annotation is left.
    let editor_data = editor_data.filter(|json| !created_stream_ids.is_empty() || json.trim() != "{}");
    if !created_stream_ids.is_empty() {
        let overlay_array = Object::Array(created_stream_ids.into_iter().map(Object::Reference).collect());
        doc.catalog_mut()?.set("PDFKit_OverlayStreams", overlay_array);
    }

    if let Some(json_str) = editor_data {
        let stream = Stream::new(Dictionary::new(), json_str.into_bytes());
        let stream_id = doc.add_object(stream);
        doc.catalog_mut()?.set("PDFKit_EditorData", Object::Reference(stream_id));
    } else if let Ok(cat) = doc.catalog_mut() {
        cat.remove(b"PDFKit_EditorData");
    }

    if let Some(purge) = purge {
        purge.finish(&mut doc)?;
    }

    save_document(&mut doc, output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    drop(doc);
    Ok(result)
}

/// Compresses the document and puts it in the place of `output`.
pub fn save_document(doc: &mut Document, output: &Path) -> Result<(), PdfError> {
    doc.compress();
    replace_file(output, |file| Ok(doc.save_to(file)?))
}

/// Writes a new file next to `output` and then puts it in its place. An existing
/// file keeps its old content until the new one is complete.
///
/// The editor offers another place to save when it reads one of the three
/// messages below, see `isTargetBlocked` in `saveDocument.ts`.
pub fn replace_file(
    output: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> Result<(), PdfError>,
) -> Result<(), PdfError> {
    let blocked = |message: &str| PdfError::Custom(message.into());
    if std::fs::metadata(output).is_ok_and(|m| m.is_file() && m.permissions().readonly()) {
        return Err(blocked("Dosya salt okunur olduğu için üzerine yazılamadı. Lütfen farklı bir adla kaydedin."));
    }

    let stem = output.file_stem().and_then(|s| s.to_str()).unwrap_or("doc");
    let temp = output.with_file_name(format!("{stem}.pdfkit_tmp_{}.pdf", std::process::id()));
    let file = File::create(&temp).map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => blocked("Bu klasöre yazma izniniz yok. Lütfen başka bir klasör seçin."),
        ErrorKind::NotFound => blocked("Klasör bulunamadı. Sürücü çıkarılmış olabilir. Lütfen başka bir klasör seçin."),
        _ => e.into(),
    })?;
    let written = (|| {
        let mut writer = BufWriter::new(file);
        write(&mut writer)?;
        writer.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        // Replacing needs the right to delete the old file, which a program that
        // has it open may deny. It can still allow others to write into it.
        std::fs::rename(&temp, output)
            .or_else(|_| std::fs::copy(&temp, output).map(|_| ()))
            .map_err(|e| match e.kind() {
                ErrorKind::PermissionDenied => blocked(FILE_IN_USE),
                _ if matches!(e.raw_os_error(), Some(32 | 33)) => blocked(FILE_IN_USE),
                _ => e.into(),
            })
    })();
    let _ = std::fs::remove_file(&temp);
    written
}

/// Registers the overlay picture on the page and returns the drawing operators.
fn overlay_image_content(
    doc: &mut Document,
    page_id: ObjectId,
    overlay: &PageOverlay,
    name: &str,
) -> Result<String, PdfError> {
    let image_id = build_rgba_image_xobject(doc, &overlay.png_data)?;
    let name = add_page_resource(doc, page_id, "XObject", name, image_id)?;
    let view = PageView::of(doc, page_id);
    let (page_w, page_h) = view.size();
    let [x, y, w, h] = overlay.bbox.unwrap_or([0.0, 0.0, page_w, page_h]);
    let matrix = concat([w, 0.0, 0.0, h, x, y], view.to_user_space());
    Ok(format!("q\n{} cm\n/{name} Do\nQ\n", matrix_operands(matrix, 2)))
}

/// Drawing operators for overlay texts, placed like the editor canvas does it:
/// left aligned, first line hanging from the top edge of the text box.
fn overlay_text_content(
    doc: &mut Document,
    page_id: ObjectId,
    texts: &[OverlayText],
    run: &TextRun,
) -> Result<String, PdfError> {
    let view = PageView::of(doc, page_id);
    let (_, page_h) = view.size();
    let mut content = String::new();
    for item in texts {
        let numbers = [item.x, item.y, item.font_size];
        if item.text.trim().is_empty() || item.font_size <= 0.0 || numbers.iter().any(|n| !n.is_finite()) {
            continue;
        }
        let font_name = run.register(doc, page_id)?;
        content.push_str("q\n");
        if item.opacity < 1.0 {
            let state = opacity_state(doc, item.opacity);
            let name = add_page_resource(doc, page_id, "ExtGState", GRAPHICS_STATE_NAME, state)?;
            content.push_str(&format!("/{name} gs\n"));
        }
        let [r, g, b] = parse_hex_color(&item.color);
        content.push_str(&format!("{r:.3} {g:.3} {b:.3} rg\nBT\n/{font_name} {:.2} Tf\n", item.font_size));

        let spacing = item.line_height.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(DEFAULT_LINE_HEIGHT);
        let mut baseline = page_h - item.y - run.baseline_offset(item.font_size);
        let text = item.text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', " ");
        for line in text.split('\n') {
            if !line.trim().is_empty() {
                let placed = concat([1.0, 0.0, 0.0, 1.0, item.x, baseline], view.to_user_space());
                content.push_str(&format!("{} Tm\n{}\n", matrix_operands(placed, 4), run.show(line)));
            }
            baseline -= item.font_size * spacing;
        }
        content.push_str("ET\nQ\n");
    }
    Ok(content)
}

/// `#rrggbb` as PDF color components; black when it cannot be read.
fn parse_hex_color(color: &str) -> [f64; 3] {
    let value = color
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6)
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .unwrap_or(0);
    [value >> 16, (value >> 8) & 0xFF, value & 0xFF].map(|part| f64::from(part) / 255.0)
}

pub fn read_editor_document(path: &Path) -> Result<EditorLoadResult, PdfError> {
    let mut doc = load_pdf(path)?;
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }
    sync_editor_data(&mut doc);

    let annotations_json = get_catalog_stream_string(&doc, EDITOR_DATA);
    let mut clean_pdf_bytes = None;
    if annotations_json.is_some() && strip_pdfkit_overlays(&mut doc) {
        let mut buf = Vec::new();
        doc.save_to(&mut buf)?;
        clean_pdf_bytes = Some(buf);
    }
    Ok(EditorLoadResult { annotations_json, clean_pdf_bytes })
}

/// Like [`read_editor_document`] for a file that needs a password. The bytes
/// are always returned, because the file itself cannot be shown.
pub fn read_protected_document(path: &Path, password: &str) -> Result<EditorLoadResult, PdfError> {
    let mut doc = load_pdf_bytes(&std::fs::read(path)?, Some(password))?;
    doc.encryption_state = None;
    sync_editor_data(&mut doc);

    let annotations_json = get_catalog_stream_string(&doc, EDITOR_DATA);
    if annotations_json.is_some() {
        strip_pdfkit_overlays(&mut doc);
    }
    let mut buf = Vec::new();
    doc.save_to(&mut buf)?;
    Ok(EditorLoadResult { annotations_json, clean_pdf_bytes: Some(buf) })
}

const EDITOR_DATA: &[u8] = b"PDFKit_EditorData";
const OVERLAY_STREAMS: &[u8] = b"PDFKit_OverlayStreams";

/// How the page is shown: size, and where its corners lie in user space.
fn view_fingerprint(doc: &Document, page_id: ObjectId) -> Object {
    let view = PageView::of(doc, page_id);
    let (width, height) = view.size();
    let numbers = view.to_user_space().into_iter().chain([width, height]);
    Object::Array(numbers.map(|n| Object::Real(n as f32)).collect())
}

fn same_view(a: &Object, b: &Object) -> bool {
    let (Ok(a), Ok(b)) = (a.as_array(), b.as_array()) else { return false };
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            matches!((a.as_float(), b.as_float()), (Ok(a), Ok(b)) if (a - b).abs() < 0.01)
        })
}

/// Brings the embedded annotations in line with the pages as they are now.
///
/// Since they were saved, pages may have been moved, turned, cropped or removed
/// by the page tools or another program. Annotations follow their page as long
/// as it looks the same. Otherwise they stay visible as part of the page but
/// can no longer be edited; those of removed pages are deleted.
pub fn sync_editor_data(doc: &mut Document) {
    let listed: Vec<ObjectId> = match doc.catalog().and_then(|c| c.get(OVERLAY_STREAMS)) {
        Ok(Object::Array(items)) => items.iter().filter_map(|v| v.as_reference().ok()).collect(),
        _ => return,
    };
    let Some(json) = get_catalog_stream_string(doc, EDITOR_DATA) else { return };
    let Ok(old) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&json) else { return };

    // Streams written before this was recorded have no origin and count as unmoved.
    let origin = |doc: &Document, id: ObjectId| -> Option<i64> {
        doc.get_object(id).and_then(Object::as_stream).ok()?.dict.get(OVERLAY_PAGE.as_bytes()).ok()?.as_i64().ok()
    };
    let known: HashSet<i64> = listed.iter().filter_map(|id| origin(doc, *id)).collect();
    if known.is_empty() {
        return;
    }

    let mut kept_streams = Vec::new();
    let mut pages = BTreeMap::new();
    let mut seen = HashSet::new();
    let mut page_count = 0;
    for (number, page_id) in doc.get_pages() {
        page_count = number;
        // A page that occurs twice is one object; it can carry one set of annotations.
        if !seen.insert(page_id) {
            continue;
        }
        let own: Vec<ObjectId> =
            page_content_refs(doc, page_id).into_iter().filter(|id| listed.contains(id)).collect();
        let Some(from) = own.iter().find_map(|id| origin(doc, *id)) else {
            kept_streams.extend(own);
            continue;
        };
        let view = view_fingerprint(doc, page_id);
        let unchanged = own.iter().all(|id| {
            doc.get_object(*id)
                .and_then(Object::as_stream)
                .and_then(|s| s.dict.get(OVERLAY_VIEW.as_bytes()))
                .is_ok_and(|saved| same_view(saved, &view))
        });
        if unchanged {
            kept_streams.extend(own);
            if let Some(items) = old.get(&from.to_string()) {
                pages.insert(number.to_string(), items.clone());
            }
        }
    }
    // Annotations that draw nothing have no stream to go by.
    for (number, items) in &old {
        let page: i64 = number.parse().unwrap_or(0);
        if !known.contains(&page) && page >= 1 && page <= i64::from(page_count) {
            pages.entry(number.clone()).or_insert_with(|| items.clone());
        }
    }
    if pages == old && kept_streams.len() == listed.len() {
        return;
    }

    let data = serde_json::to_vec(&pages).unwrap_or_else(|_| b"{}".to_vec());
    let data_id = doc.add_object(Stream::new(Dictionary::new(), data));
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.set(EDITOR_DATA, Object::Reference(data_id));
        catalog.set(OVERLAY_STREAMS, Object::Array(kept_streams.into_iter().map(Object::Reference).collect()));
    }
    prune_unreachable(doc);
}

/// Takes PDFKit's own layers out of the pages, and the annotations behind them
/// out of the file. Returns whether there were any layers.
pub fn strip_pdfkit_overlays(doc: &mut Document) -> bool {
    sync_editor_data(doc);
    // Old annotations must not stay behind unseen: they may be redacted by now.
    let had_data = doc.catalog_mut().is_ok_and(|catalog| catalog.remove(EDITOR_DATA).is_some());
    let had_layers = strip_layers(doc);
    if had_data || had_layers {
        prune_unreachable(doc);
    }
    had_layers
}

fn strip_layers(doc: &mut Document) -> bool {
    let Ok(cat) = doc.catalog() else { return false };
    let overlay_stream_ids: Vec<ObjectId> = match cat.get(b"PDFKit_OverlayStreams") {
        Ok(Object::Array(arr)) => arr.iter().filter_map(|obj| obj.as_reference().ok()).collect(),
        _ => Vec::new(),
    };
    if overlay_stream_ids.is_empty() {
        return false;
    }
    let mut stripped_pages = Vec::new();
    for page_id in doc.get_pages().into_values() {
        let Ok(page_dict) = doc.get_dictionary_mut(page_id) else { continue };
        let Ok(Object::Array(contents)) = page_dict.get_mut(b"Contents") else { continue };
        let before = contents.len();
        contents.retain(|item| !item.as_reference().is_ok_and(|id| overlay_stream_ids.contains(&id)));
        if contents.len() != before {
            stripped_pages.push(page_id);
        }
    }
    for id in &overlay_stream_ids {
        doc.objects.remove(id);
    }
    if let Ok(cat_mut) = doc.catalog_mut() {
        cat_mut.remove(b"PDFKit_OverlayStreams");
    }
    // Pictures and fonts of deleted overlays must not linger in the file.
    drop_unused_entries(
        doc,
        &stripped_pages,
        &[OVERLAY_IMAGE_NAME, UNICODE_FONT_NAME, GRAPHICS_STATE_NAME],
    );
    true
}

fn get_catalog_stream_string(doc: &Document, key: &[u8]) -> Option<String> {
    let cat = doc.catalog().ok()?;
    let obj = cat.get(key).ok()?;
    match obj {
        Object::Reference(id) => {
            let stream = doc.get_object(*id).ok()?.as_stream().ok()?;
            let content = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
            String::from_utf8(content).ok()
        }
        Object::String(bytes, _) => String::from_utf8(bytes.clone()).ok(),
        _ => None,
    }
}

fn build_rgba_image_xobject(doc: &mut Document, bytes: &[u8]) -> Result<ObjectId, PdfError> {
    let img = image::load_from_memory(bytes).map_err(|e| PdfError::Image(e.to_string()))?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    let pixels = rgba.as_raw();

    let mut rgb_bytes = Vec::with_capacity((width * height * 3) as usize);
    let mut alpha_bytes = Vec::with_capacity((width * height) as usize);
    let mut has_transparency = false;

    for chunk in pixels.chunks_exact(4) {
        rgb_bytes.push(chunk[0]);
        rgb_bytes.push(chunk[1]);
        rgb_bytes.push(chunk[2]);
        let a = chunk[3];
        alpha_bytes.push(a);
        if a < 255 {
            has_transparency = true;
        }
    }

    let mut rgb_encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    rgb_encoder.write_all(&rgb_bytes)?;
    let compressed_rgb = rgb_encoder.finish()?;

    let mut image_dict = Dictionary::from_iter(vec![
        ("Type", Object::Name(b"XObject".to_vec())),
        ("Subtype", Object::Name(b"Image".to_vec())),
        ("Width", Object::Integer(i64::from(width))),
        ("Height", Object::Integer(i64::from(height))),
        ("ColorSpace", Object::Name(b"DeviceRGB".to_vec())),
        ("BitsPerComponent", Object::Integer(8)),
        ("Filter", Object::Name(b"FlateDecode".to_vec())),
    ]);

    if has_transparency {
        let mut alpha_encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        alpha_encoder.write_all(&alpha_bytes)?;
        let compressed_alpha = alpha_encoder.finish()?;

        let smask_dict = Dictionary::from_iter(vec![
            ("Type", Object::Name(b"XObject".to_vec())),
            ("Subtype", Object::Name(b"Image".to_vec())),
            ("Width", Object::Integer(i64::from(width))),
            ("Height", Object::Integer(i64::from(height))),
            ("ColorSpace", Object::Name(b"DeviceGray".to_vec())),
            ("BitsPerComponent", Object::Integer(8)),
            ("Filter", Object::Name(b"FlateDecode".to_vec())),
        ]);
        let smask_stream = Stream::new(smask_dict, compressed_alpha);
        let smask_id = doc.add_object(smask_stream);
        image_dict.set("SMask", Object::Reference(smask_id));
    }

    let image_stream = Stream::new(image_dict, compressed_rgb);
    let img_id = doc.add_object(image_stream);
    Ok(img_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without a system font the watermark falls back to base-14 Helvetica:
    /// Turkish letters degrade, everything in Latin-1 stays correct.
    #[test]
    fn watermark_without_system_font_uses_helvetica() {
        let dir = std::env::temp_dir().join(format!("pdfkit_wm_fallback_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (src, marked, clean) = (dir.join("src.pdf"), dir.join("marked.pdf"), dir.join("clean.pdf"));
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let page_id = doc.add_object(Dictionary::from_iter(vec![
            ("Type", Object::Name(b"Page".to_vec())),
            ("Parent", Object::Reference(pages_id)),
        ]));
        doc.set_object(
            pages_id,
            Dictionary::from_iter(vec![
                ("Type", Object::Name(b"Pages".to_vec())),
                ("Kids", Object::Array(vec![Object::Reference(page_id)])),
                ("Count", Object::Integer(1)),
            ]),
        );
        let catalog = doc.add_object(Dictionary::from_iter(vec![
            ("Type", Object::Name(b"Catalog".to_vec())),
            ("Pages", Object::Reference(pages_id)),
        ]));
        doc.trailer.set("Root", catalog);
        doc.save(&src).unwrap();

        apply_watermark(&src, &marked, "GİZLİ (çöğ)", 40.0, 0.3, None).unwrap();
        let doc = Document::load(&marked).unwrap();
        let content = String::from_utf8(doc.get_page_content(doc.get_pages()[&1])).unwrap();
        assert!(content.contains(r"(GIZLI \(\347\366g\)) Tj"), "{content}");

        remove_watermark_doc(&marked, &clean, None, None).unwrap();
        let doc = Document::load(&clean).unwrap();
        assert!(!String::from_utf8_lossy(&doc.get_page_content(doc.get_pages()[&1])).contains("Tj"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
