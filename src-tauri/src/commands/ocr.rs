//! Text recognition (OCR) and searchable PDFs.
//!
//! The UI drives a session: `ocr_start` loads the document once and reports
//! which pages still lack text, `ocr_recognize_page` takes one rendered page at
//! a time and keeps the words here, and `ocr_save_pdf` / `ocr_save_text` write
//! the result. Everything stays in memory and on this machine; no temp images.

pub mod engine;
mod glyphless;
pub mod text_layer;

use crate::commands::conversion::{txt, PageTextData};
use crate::error::PdfError;
use crate::load::load_pdf;
use crate::pdfutil::validate_output_path;
use crate::types::OpResult;
use engine::{GrayPage, OcrLanguage, Recogniser, RecognisedPage};
use lopdf::{Document, ObjectId, SaveOptions};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::ipc::{InvokeBody, Request};
use text_layer::PageText;

// ---------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------

/// One document being recognised.
pub struct OcrSession {
    doc: Document,
    page_ids: BTreeMap<u32, ObjectId>,
    existing: BTreeMap<u32, PageText>,
    recogniser: Option<Arc<Recogniser>>,
    results: BTreeMap<u32, PageResult>,
}

struct PageResult {
    recognised: RecognisedPage,
    /// Already part of `doc`, so saving again need not write it twice.
    applied: bool,
}

impl OcrSession {
    pub fn open(input: &Path) -> Result<Self, PdfError> {
        let doc = load_pdf(input)?;
        // lopdf silently unlocks files that only carry an owner password.
        // Saving would then drop the owner's restrictions, so refuse those too.
        if doc.was_encrypted() {
            return Err(PdfError::Encrypted);
        }
        let page_ids = doc.get_pages();
        let existing = page_ids
            .iter()
            .map(|(number, id)| (*number, text_layer::inspect_page(&doc, *id)))
            .collect();
        Ok(Self { doc, page_ids, existing, recogniser: None, results: BTreeMap::new() })
    }

    pub fn pages(&self) -> Vec<PageStatus> {
        self.existing.iter().map(|(page, text)| PageStatus { page: *page, text: *text }).collect()
    }

    /// Fails for unknown pages and, unless `force` is set, for pages that
    /// already hold text.
    fn check_page(&self, page: u32, force: bool) -> Result<(), PdfError> {
        match self.existing.get(&page) {
            None => Err(PdfError::PageOutOfBounds { page, page_count: self.page_ids.len() as u32 }),
            Some(PageText::None) => Ok(()),
            Some(_) if force => Ok(()),
            Some(_) => Err(PdfError::Custom(format!("{page}. sayfada zaten seçilebilir metin var."))),
        }
    }

    fn recogniser(&mut self, language: &str) -> Result<Arc<Recogniser>, PdfError> {
        if let Some(current) = self.recogniser.as_ref().filter(|r| r.language() == language) {
            return Ok(Arc::clone(current));
        }
        let fresh = Arc::new(Recogniser::new(language)?);
        self.recogniser = Some(Arc::clone(&fresh));
        Ok(fresh)
    }

    pub fn set_result(&mut self, page: u32, recognised: RecognisedPage) {
        self.results.insert(page, PageResult { recognised, applied: false });
    }

    /// Writes all recognised pages at once. May be called again, e.g. after a
    /// failed save or with a different target.
    pub fn save_pdf(&mut self, output: &Path) -> Result<OpResult, PdfError> {
        validate_output_path(output, &["pdf"])?;
        if self.results.is_empty() {
            return Err(PdfError::EmptyOutput);
        }
        for (page, result) in self.results.iter_mut().filter(|(_, r)| !r.applied) {
            text_layer::apply(&mut self.doc, self.page_ids[page], &result.recognised)?;
            result.applied = true;
        }
        text_layer::remove_unused_layers(&mut self.doc);
        save_atomically(&mut self.doc, output)?;
        Ok(OpResult {
            outputs: vec![output.to_string_lossy().into_owned()],
            total_pages: self.page_ids.len() as u32,
            total_size_bytes: std::fs::metadata(output)?.len(),
        })
    }

    pub fn save_text(&self, output: &Path) -> Result<(), PdfError> {
        validate_output_path(output, &["txt"])?;
        if self.results.is_empty() {
            return Err(PdfError::EmptyOutput);
        }
        let pages: Vec<PageTextData> = self
            .results
            .iter()
            .map(|(page, result)| PageTextData { page: *page, text: result.recognised.text() })
            .collect();
        txt::generate_txt(output, &pages)
    }
}

/// Writes next to the target and renames, so a failure half way never leaves a
/// damaged file behind, even when overwriting.
fn save_atomically(doc: &mut Document, output: &Path) -> Result<(), PdfError> {
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    let temp = output.with_file_name(format!(".{name}.{}.tmp", std::process::id()));

    // Files that packed their objects would grow a lot if written unpacked.
    let packed = doc.objects.values().any(|o| o.type_name().is_ok_and(|t| t == b"ObjStm"));
    let options = SaveOptions::builder().use_object_streams(packed).use_xref_streams(packed).build();

    let written = (|| {
        let mut file = BufWriter::new(std::fs::File::create(&temp)?);
        doc.save_with_options(&mut file, options)?;
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        std::fs::rename(&temp, output)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    Ok(written?)
}

type SharedSession = Arc<Mutex<OcrSession>>;

static SESSIONS: Mutex<BTreeMap<u32, SharedSession>> = Mutex::new(BTreeMap::new());
static NEXT_SESSION: AtomicU32 = AtomicU32::new(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn find_session(id: u32) -> Result<SharedSession, PdfError> {
    lock(&SESSIONS)
        .get(&id)
        .cloned()
        .ok_or_else(|| PdfError::Custom("Metin tanıma oturumu kapanmış.".into()))
}

async fn blocking<T, F>(work: F) -> Result<T, PdfError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, PdfError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct PageStatus {
    pub page: u32,
    pub text: PageText,
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrSessionInfo {
    pub id: u32,
    pub pages: Vec<PageStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrPageText {
    pub page: u32,
    pub text: String,
    pub word_count: usize,
}

/// Recognition languages installed on this PC. May be empty.
#[tauri::command]
pub async fn ocr_languages() -> Result<Vec<OcrLanguage>, PdfError> {
    blocking(engine::available_languages).await
}

/// Loads a document and reports which of its pages already hold text.
#[tauri::command]
pub async fn ocr_start(input: String) -> Result<OcrSessionInfo, PdfError> {
    blocking(move || {
        let session = OcrSession::open(Path::new(&input))?;
        let pages = session.pages();
        let id = NEXT_SESSION.fetch_add(1, Ordering::Relaxed);
        lock(&SESSIONS).insert(id, Arc::new(Mutex::new(session)));
        Ok(OcrSessionInfo { id, pages })
    })
    .await
}

/// Recognises one page. The request body is the rendered page as raw 8-bit
/// grayscale pixels; everything else travels in headers, because a binary
/// invoke carries no other arguments.
#[tauri::command]
pub async fn ocr_recognize_page(request: Request<'_>) -> Result<OcrPageText, PdfError> {
    let bad_request = || PdfError::Custom("Geçersiz metin tanıma isteği.".into());
    let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok());
    let numeric = |name: &str| header(name).and_then(|v| v.parse::<u32>().ok()).ok_or_else(bad_request);

    let session = find_session(numeric("x-ocr-session")?)?;
    let page = numeric("x-ocr-page")?;
    let (width, height) = (numeric("x-ocr-width")?, numeric("x-ocr-height")?);
    let language = header("x-ocr-language").ok_or_else(bad_request)?.to_string();
    let force = header("x-ocr-force") == Some("1");
    let pixels = match request.body() {
        InvokeBody::Raw(bytes) => bytes.clone(),
        // Tauri falls back to JSON when the webview blocks its binary channel.
        InvokeBody::Json(value) => serde_json::from_value(value.clone()).map_err(|_| bad_request())?,
    };

    blocking(move || {
        let recogniser = {
            let mut session = lock(&session);
            session.check_page(page, force)?;
            session.recogniser(&language)?
        };
        let recognised = recogniser.recognise(GrayPage::new(width, height, pixels)?)?;
        let result = OcrPageText {
            page,
            text: recognised.text(),
            word_count: recognised.word_count(),
        };
        lock(&session).set_result(page, recognised);
        Ok(result)
    })
    .await
}

/// Saves the document with an invisible text layer on every recognised page.
#[tauri::command]
pub async fn ocr_save_pdf(session: u32, output: String) -> Result<OpResult, PdfError> {
    let session = find_session(session)?;
    blocking(move || lock(&session).save_pdf(Path::new(&output))).await
}

/// Saves the recognised text of all pages as a TXT file.
#[tauri::command]
pub async fn ocr_save_text(session: u32, output: String) -> Result<(), PdfError> {
    let session = find_session(session)?;
    blocking(move || lock(&session).save_text(Path::new(&output))).await
}

/// Frees the document held for a session.
#[tauri::command]
pub async fn ocr_close(session: u32) {
    let removed = lock(&SESSIONS).remove(&session);
    // Dropping a large document takes a moment; keep that off the IPC thread.
    let _ = tauri::async_runtime::spawn_blocking(move || drop(removed)).await;
}
