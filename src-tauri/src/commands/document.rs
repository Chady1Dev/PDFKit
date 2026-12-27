use crate::error::PdfError;
use crate::ipc::ReservedFrame;
use crate::types::PdfInfo;
use lopdf::Document;
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Reads basic metadata of a PDF: page count, version, encryption flag, size.
#[tauri::command]
pub async fn get_pdf_info(path: String) -> Result<PdfInfo, PdfError> {
    tauri::async_runtime::spawn_blocking(move || read_info(PathBuf::from(path)))
        .await
        .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn read_info(path: PathBuf) -> Result<PdfInfo, PdfError> {
    let bytes = std::fs::read(&path)?;
    let info = |page_count, version, encrypted| PdfInfo {
        path: path.to_string_lossy().into_owned(),
        page_count,
        version,
        encrypted,
        file_size_bytes: bytes.len() as u64,
    };

    // Resolves only the xref table, the catalog and the page tree root. A
    // positive page count for an encrypted file means that the empty password
    // opened it, which `Document::load` reports as "not encrypted" too.
    if let Ok(meta) = Document::load_metadata_mem(&bytes) {
        if meta.page_count > 0 {
            return Ok(info(meta.page_count, meta.version, false));
        }
    }

    // Password needed, or an unusual page tree: ask the full parser.
    match crate::load::load_pdf_bytes(&bytes, None) {
        Ok(doc) => Ok(info(doc.get_pages().len() as u32, doc.version.clone(), false)),
        Err(PdfError::Encrypted) => Ok(info(0, String::new(), true)),
        Err(e) => Err(e),
    }
}

// ============================================================================
// Opening a document in the editor
// ============================================================================

/// Metadata part of the `open_document` response.
#[derive(Debug, Serialize)]
struct OpenDocumentMeta {
    /// The file has an `/Encrypt` dictionary. It may still open without a
    /// password; pdf.js decides that and reports a password error if needed.
    encrypted: bool,
    /// Only known when it was cheap to find out; pdf.js counts pages anyway.
    page_count: Option<u32>,
    version: String,
    /// Size of the file on disk.
    size: u64,
    /// The first blob is the PDF without PDFKit's own overlays, not the file.
    clean: bool,
    /// A second blob holds the editable annotations as UTF-8 JSON.
    has_annotations: bool,
}

/// Loads everything the editor needs to show a file, with one disk read.
///
/// Response: frame with [`OpenDocumentMeta`]; blob 0 is the PDF, blob 1 (if
/// `has_annotations`) the editable annotations. `lopdf` parses the file only if
/// it may contain PDFKit editor data, so ordinary files are just passed through.
///
/// With a `password`, blob 0 is always the decrypted document.
#[tauri::command]
pub async fn open_document(path: String, password: Option<String>) -> Result<tauri::ipc::Response, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = clean_input_path(&path);
        match password {
            Some(password) => read_protected_frame(path, &password),
            None => read_document_frame(path),
        }
        .map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn read_document_frame(path: &Path) -> Result<Vec<u8>, PdfError> {
    crate::pdfutil::validate_output_path(path, &["pdf"])?;
    let (mut file, size) = open_limited(path)?;
    let frame = ReservedFrame::read(&mut file, size as usize)?;
    drop(file);

    let bytes = frame.blob();
    let (encrypted, page_count) = if find(bytes, b"/Encrypt").is_none() {
        (false, None)
    } else {
        // The name may also occur in ordinary content, so look at the trailer.
        match optional_parse(|| Document::load_metadata_mem(bytes)) {
            Some(meta) => (meta.encrypted, Some(meta.page_count).filter(|&n| n > 0)),
            None => (true, None),
        }
    };
    let mut meta = OpenDocumentMeta {
        encrypted,
        page_count,
        version: header_version(bytes),
        size: bytes.len() as u64,
        clean: false,
        has_annotations: false,
    };

    if may_have_editor_data(bytes) {
        if let Some(editor) = optional_parse(|| super::annotate::read_editor_document(path)) {
            if let Some(json) = editor.annotations_json {
                meta.has_annotations = true;
                if let Some(clean) = editor.clean_pdf_bytes.filter(|b| !b.is_empty()) {
                    meta.clean = true;
                    return crate::ipc::build_frame(&meta, &[&clean, json.as_bytes()]);
                }
                return frame.finish(&meta, &[json.as_bytes()]);
            }
        }
    }
    frame.finish(&meta, &[])
}

fn read_protected_frame(path: &Path, password: &str) -> Result<Vec<u8>, PdfError> {
    crate::pdfutil::validate_output_path(path, &["pdf"])?;
    let (file, size) = open_limited(path)?;
    drop(file);
    let editor = super::annotate::read_protected_document(path, password)?;
    let pdf = editor.clean_pdf_bytes.unwrap_or_default();
    let meta = OpenDocumentMeta {
        encrypted: true,
        page_count: None,
        version: header_version(&pdf),
        size,
        clean: true,
        has_annotations: editor.annotations_json.is_some(),
    };
    match &editor.annotations_json {
        Some(json) => crate::ipc::build_frame(&meta, &[&pdf, json.as_bytes()]),
        None => crate::ipc::build_frame(&meta, &[&pdf]),
    }
}

/// Runs a parse the editor can do without. A damaged file that lopdf rejects,
/// or even panics on, may still open in pdf.js, which then also produces the
/// error or password prompt that the user sees.
fn optional_parse<T, E>(parse: impl FnOnce() -> Result<T, E>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(parse)).ok()?.ok()
}

fn header_version(bytes: &[u8]) -> String {
    let head = &bytes[..bytes.len().min(1024)];
    find(head, b"%PDF-")
        .map(|at| &head[at + 5..])
        .map(|rest| {
            rest.iter()
                .take_while(|b| b.is_ascii_digit() || **b == b'.')
                .map(|&b| b as char)
                .collect()
        })
        .unwrap_or_default()
}

const EDITOR_DATA_KEY: &[u8] = b"PDFKit_EditorData";

/// Cheaply rules out PDFKit editor data; `true` means "parse it to find out".
///
/// The key sits in the document catalog. PDFKit saves with lopdf's `save`,
/// which writes every object uncompressed, so the key is plainly visible in its
/// own files. Another program may have rewritten the file since and packed the
/// catalog into a compressed object stream, so those are inflated and searched
/// as well. Anything that cannot be inspected this way counts as "maybe".
fn may_have_editor_data(bytes: &[u8]) -> bool {
    if find(bytes, EDITOR_DATA_KEY).is_some() {
        return true;
    }
    let mut from = 0;
    while let Some(at) = find(&bytes[from..], b"/ObjStm") {
        let at = from + at;
        if !object_stream_lacks_editor_data(bytes, at) {
            return true;
        }
        from = at + 1;
    }
    false
}

/// Looks into the object stream whose dictionary contains offset `at`.
/// `true` only if its whole content was seen and does not contain the key;
/// `false` also for other filters, predictors, encryption and damage.
fn object_stream_lacks_editor_data(bytes: &[u8], at: usize) -> bool {
    const MAX_DICT: usize = 2048;
    const MAX_INFLATED: u64 = 64 * 1024 * 1024;

    let window_start = at.saturating_sub(MAX_DICT);
    let window_end = bytes.len().min(at + MAX_DICT);
    let (Some(dict_start), Some(dict_end)) = (
        rfind(&bytes[window_start..at], b"obj"),
        find(&bytes[at..window_end], b"stream"),
    ) else {
        return false;
    };
    let dict = &bytes[window_start + dict_start..at + dict_end];
    let has = |name: &[u8]| find(dict, name).is_some();

    // Unfiltered content is plain text, which the caller already searched,
    // unless the document is encrypted.
    if !has(b"/Filter") {
        return find(bytes, b"/Encrypt").is_none();
    }
    // A filter array may be a chain of several filters.
    if !has(b"/FlateDecode") || has(b"/DecodeParms") || has(b"[") {
        return false;
    }

    let mut data = &bytes[at + dict_end + b"stream".len()..];
    data = data.strip_prefix(b"\r").unwrap_or(data);
    data = data.strip_prefix(b"\n").unwrap_or(data);
    let mut content = Vec::new();
    let inflated = flate2::read::ZlibDecoder::new(data)
        .take(MAX_INFLATED)
        .read_to_end(&mut content);
    inflated.is_ok()
        && !content.is_empty()
        && (content.len() as u64) < MAX_INFLATED
        && find(&content, EDITOR_DATA_KEY).is_none()
}

/// Substring search (Horspool): skips up to `needle.len()` bytes at a time,
/// which keeps scanning a large file in the low milliseconds.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let last = needle.len().checked_sub(1)?;
    let mut skip = [needle.len(); 256];
    for (i, &b) in needle[..last].iter().enumerate() {
        skip[b as usize] = last - i;
    }
    let mut end = last;
    while let Some(&b) = haystack.get(end) {
        if b == needle[last] && haystack[end - last..end] == needle[..last] {
            return Some(end - last);
        }
        end += skip[b as usize];
    }
    None
}

fn rfind(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

/// Opens Windows Explorer with the specified file selected (or folder opened).
#[tauri::command]
pub fn reveal_in_explorer(path: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::path::Path;
        use std::process::Command;

        // Sanitize to prevent command/argument injection
        let clean_path = path
            .replace('/', "\\")
            .replace('"', "")
            .replace(['\r', '\n', '\0'], "");
        let p = Path::new(&clean_path);

        if p.is_file() || (p.extension().is_some() && p.parent().map_or(false, |par| par.exists())) {
            Command::new("explorer")
                .raw_arg(format!("/select,\"{}\"", clean_path))
                .spawn()
                .map_err(|e| e.to_string())?;
        } else if p.is_dir() {
            Command::new("explorer")
                .raw_arg(format!("\"{}\"", clean_path))
                .spawn()
                .map_err(|e| e.to_string())?;
        } else if let Some(parent) = p.parent().filter(|par| par.exists()) {
            Command::new("explorer")
                .raw_arg(format!("\"{}\"", parent.display()))
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            Command::new("explorer")
                .raw_arg(format!("\"{}\"", clean_path))
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Ok(())
    }
}

/// Strips the quotes that command lines and "Copy as path" put around paths.
fn clean_input_path(path: &str) -> &Path {
    Path::new(path.trim_matches('"').trim_matches('\'').trim())
}

/// Opens a file for reading, refusing sizes the editor cannot handle.
fn open_limited(path: &Path) -> Result<(std::fs::File, u64), PdfError> {
    let file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > 512 * 1024 * 1024 {
        return Err(PdfError::Custom(
            "Dosya boyutu güvenlik sınırını (512 MB) aşıyor.".into(),
        ));
    }
    Ok((file, size))
}

/// Reads the entire contents of a file as raw bytes from disk.
/// Bypasses webview sandbox / scope limitations so that files opened via
/// command line arguments, Windows "Open With", file associations, or drag-and-drop
/// can be loaded into pdf.js without permission errors.
///
/// The bytes cross the IPC as a raw body, not as JSON.
#[tauri::command]
pub async fn read_binary_file(path: String) -> Result<tauri::ipc::Response, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        read_binary(clean_input_path(&path)).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn read_binary(path: &Path) -> Result<Vec<u8>, PdfError> {
    const ALLOWED_READ_EXTS: &[&str] = &[
        "pdf", "png", "jpg", "jpeg", "webp", "bmp", "gif", "tiff", "tif",
    ];
    crate::pdfutil::validate_output_path(path, ALLOWED_READ_EXTS)?;
    let (mut file, size) = open_limited(path)?;
    let mut bytes = Vec::with_capacity(size as usize + 1);
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::annotate::{apply_overlays, PageOverlay};
    use crate::ipc::Frame;
    use lopdf::{dictionary, Object, SaveOptions, Stream};
    use serde_json::Value;

    const ANNOTATIONS: &str = r##"{"1":[{"id":"a1","type":"text","text":"Çağ"}]}"##;

    fn workspace(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pdfkit_open_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(pages: usize) -> Document {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let kids: Vec<Object> = (0..pages)
            .map(|i| {
                let text = format!("BT /F1 12 Tf 50 700 Td (Page {i}) Tj ET");
                let contents = doc.add_object(Stream::new(dictionary! {}, text.into_bytes()));
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => pages_id, "Contents" => contents,
                    "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
                })
                .into()
            })
            .collect();
        doc.objects.insert(
            pages_id,
            dictionary! { "Type" => "Pages", "Count" => pages as i64, "Kids" => kids }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        doc
    }

    fn png() -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 128]))
            .write_to(&mut buf, image::ImageFormat::Png)
            .unwrap();
        buf.into_inner()
    }

    /// A file as the editor saves it: one overlay plus the editable data.
    fn save_with_editor_data(dir: &Path) -> PathBuf {
        let (src, out) = (dir.join("src.pdf"), dir.join("edited.pdf"));
        sample(2).save(&src).unwrap();
        let overlay = PageOverlay {
            page: 1,
            png_data: png(),
            replace_page_content: false,
            bbox: None,
            ..Default::default()
        };
        apply_overlays(&src, None, &out, vec![overlay], Some(ANNOTATIONS.into())).unwrap();
        out
    }

    /// Rewrites a file the way other tools do, with the catalog compressed.
    fn repack_with_object_streams(input: &Path, output: &Path) {
        let mut doc = Document::load(input).unwrap();
        let options = SaveOptions::builder()
            .use_object_streams(true)
            .use_xref_streams(true)
            .compression_level(6)
            .build();
        let mut buf = Vec::new();
        doc.save_with_options(&mut buf, options).unwrap();
        std::fs::write(output, buf).unwrap();
    }

    fn open(path: &Path) -> (Value, Frame) {
        let frame = Frame::parse(read_document_frame(path).unwrap()).unwrap();
        (frame.meta().unwrap(), frame)
    }

    #[test]
    fn find_matches_the_naive_search() {
        let hay = b"aabaabaaab/Encrypt aab /Encryp/EncryptMetadata";
        for needle in [&b"/Encrypt"[..], b"aaab", b"a", b"data", b"zz", b"/EncryptMetadata"] {
            let naive = hay.windows(needle.len()).position(|w| w == needle);
            assert_eq!(find(hay, needle), naive);
        }
        assert_eq!(find(b"", b"abc"), None);
        assert_eq!(find(b"ab", b"abc"), None);
    }

    #[test]
    fn ordinary_file_is_passed_through_unchanged() {
        let ws = workspace("plain");
        let path = ws.join("düz dosya.pdf");
        sample(3).save(&path).unwrap();
        let on_disk = std::fs::read(&path).unwrap();
        assert!(!may_have_editor_data(&on_disk));

        let (meta, frame) = open(&path);
        assert_eq!(meta["encrypted"], false);
        assert_eq!(meta["version"], "1.5");
        assert_eq!(meta["size"], on_disk.len());
        assert_eq!(meta["clean"], false);
        assert_eq!(meta["has_annotations"], false);
        assert_eq!(frame.blob_count(), 1);
        assert_eq!(frame.blob(0).unwrap(), &on_disk[..]);
    }

    #[test]
    fn editor_data_is_found_in_files_saved_by_pdfkit() {
        let ws = workspace("edited");
        let path = save_with_editor_data(&ws);
        let (meta, frame) = open(&path);
        assert_eq!(meta["clean"], true);
        assert_eq!(meta["has_annotations"], true);
        assert_eq!(frame.blob(1).unwrap(), ANNOTATIONS.as_bytes());
        // The overlay is gone from the bytes that are shown under the editor.
        let clean = Document::load_mem(frame.blob(0).unwrap()).unwrap();
        assert_eq!(clean.get_pages().len(), 2);
        assert!(clean.catalog().unwrap().get(b"PDFKit_OverlayStreams").is_err());
    }

    #[test]
    fn editor_data_is_found_inside_compressed_object_streams() {
        let ws = workspace("objstm");
        let packed = ws.join("packed.pdf");
        repack_with_object_streams(&save_with_editor_data(&ws), &packed);
        let bytes = std::fs::read(&packed).unwrap();
        assert!(find(&bytes, EDITOR_DATA_KEY).is_none(), "key must be compressed here");
        assert!(find(&bytes, b"/ObjStm").is_some());

        let (meta, frame) = open(&packed);
        assert_eq!(meta["has_annotations"], true);
        assert_eq!(frame.blob(1).unwrap(), ANNOTATIONS.as_bytes());
    }

    #[test]
    fn object_streams_without_editor_data_need_no_parse() {
        let ws = workspace("objstm_plain");
        let (plain, packed) = (ws.join("plain.pdf"), ws.join("packed.pdf"));
        sample(150).save(&plain).unwrap();
        repack_with_object_streams(&plain, &packed);
        let bytes = std::fs::read(&packed).unwrap();
        assert!(find(&bytes, b"/ObjStm").is_some());
        assert!(!may_have_editor_data(&bytes));
        assert_eq!(open(&packed).0["has_annotations"], false);
    }

    #[test]
    fn unfiltered_object_streams_are_searched_as_plain_text() {
        let pdf = b"1 0 obj <</Type/ObjStm/N 1/First 4>>stream\n1 0 <</Type/Catalog>>\nendstream";
        assert!(!may_have_editor_data(pdf));
        // Encrypted content is not plain text, whatever the dictionary says.
        assert!(may_have_editor_data(&[&pdf[..], b" trailer<</Encrypt 9 0 R>>"].concat()));
    }

    #[test]
    fn unreadable_object_streams_are_inconclusive() {
        for pdf in [
            &b"1 0 obj <</Type/ObjStm/Filter[/ASCII85Decode/FlateDecode]>> stream\nx"[..],
            b"1 0 obj <</Type/ObjStm/Filter/FlateDecode>> stream\nnot zlib data",
            b"1 0 obj <</Type/ObjStm/Filter/LZWDecode>> stream\nx",
            b"1 0 obj <</Type/ObjStm/Filter/FlateDecode/DecodeParms<</Predictor 12>>>> stream\nx",
            b"(some text /ObjStm)",
            b"/ObjStm",
        ] {
            assert!(may_have_editor_data(pdf));
        }
    }

    #[test]
    fn encrypted_files_keep_their_bytes_and_are_flagged() {
        let ws = workspace("encrypted");
        let (src, out) = (ws.join("src.pdf"), ws.join("enc.pdf"));
        sample(2).save(&src).unwrap();
        for (user, needs_password) in [("1234", true), ("", false)] {
            tauri::async_runtime::block_on(crate::commands::security::encrypt_pdf(
                src.to_string_lossy().into_owned(),
                out.to_string_lossy().into_owned(),
                user.into(),
                "owner".into(),
                None,
                None,
            ))
            .unwrap();
            let (meta, frame) = open(&out);
            assert_eq!(meta["encrypted"], true);
            assert_eq!(meta["page_count"], if needs_password { Value::Null } else { 2.into() });
            assert_eq!(frame.blob(0).unwrap(), std::fs::read(&out).unwrap());

            // `get_pdf_info` only asks for a password if one is really needed.
            let info = read_info(out.clone()).unwrap();
            assert_eq!(info.encrypted, needs_password);
            assert_eq!(info.page_count, if needs_password { 0 } else { 2 });
        }
    }

    #[test]
    fn info_agrees_with_a_full_parse() {
        let ws = workspace("info");
        let path = ws.join("a.pdf");
        sample(7).save(&path).unwrap();
        let packed = ws.join("b.pdf");
        repack_with_object_streams(&path, &packed);
        for file in [path, packed] {
            let doc = Document::load(&file).unwrap();
            let info = read_info(file.clone()).unwrap();
            assert_eq!(info.page_count as usize, doc.get_pages().len());
            assert_eq!(info.version, doc.version);
            assert!(!info.encrypted);
            assert_eq!(info.file_size_bytes, std::fs::metadata(&file).unwrap().len());
        }
    }

    #[test]
    fn bad_inputs_give_clear_errors() {
        let ws = workspace("bad");
        let text = ws.join("a.txt");
        std::fs::write(&text, b"x").unwrap();
        assert!(read_document_frame(&text).is_err());
        assert!(read_binary(&text).is_err());
        let missing = read_document_frame(&ws.join("yok.pdf")).unwrap_err().to_string();
        assert!(missing.starts_with("Dosya okuma/yazma hatası"), "{missing}");

        // Not a PDF: handed over as is, so that pdf.js reports the problem.
        let junk = ws.join("junk.pdf");
        std::fs::write(&junk, b"NOT A PDF").unwrap();
        assert_eq!(open(&junk).1.blob(0).unwrap(), b"NOT A PDF");
        assert!(read_info(junk).is_err());
        assert!(optional_parse(|| -> Result<(), PdfError> { panic!("damaged file") }).is_none());
        assert_eq!(clean_input_path("\"C:/a b.pdf\""), Path::new("C:/a b.pdf"));
    }
}
