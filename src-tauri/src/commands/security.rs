use crate::commands::forms::decode_pdf_string;
use crate::error::PdfError;
use crate::load::{load_pdf, load_pdf_bytes};
use crate::pdfutil::{
    add_page_resource, append_isolated_content, number, prune_unreachable, transform_box, DictLoc, Matrix,
};
use crate::types::OpResult;
use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::encryption::{EncryptionState, EncryptionVersion, Permissions};
use lopdf::{Dictionary, Document, Object, ObjectId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EncryptionPermissions {
    #[serde(default = "default_true")]
    pub allow_print: bool,
    #[serde(default = "default_true")]
    pub allow_copy: bool,
    #[serde(default = "default_true")]
    pub allow_modify: bool,
    #[serde(default = "default_true")]
    pub allow_annotate: bool,
}

impl Default for EncryptionPermissions {
    fn default() -> Self {
        Self {
            allow_print: true,
            allow_copy: true,
            allow_modify: true,
            allow_annotate: true,
        }
    }
}

/// Encrypts a PDF with AES-256 (default, V5 / PDF 2.0 / ISO 32000-2) or AES-128 (V4).
///
/// - `user_password`: required to open the document (may be empty to only
///   restrict permissions).
/// - `owner_password`: required to change permissions; falls back to the
///   user password when empty.
/// - `permissions`: granular permission flags (printing, copying, modification, annotations).
/// - `algorithm`: "aes256" (default) or "aes128".
#[tauri::command]
pub async fn encrypt_pdf(
    input: String,
    output: String,
    user_password: String,
    owner_password: String,
    permissions: Option<EncryptionPermissions>,
    algorithm: Option<String>,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        encrypt_document(
            Path::new(&input),
            Path::new(&output),
            &user_password,
            &owner_password,
            permissions.unwrap_or_default(),
            algorithm.as_deref().unwrap_or("aes256"),
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Removes password protection. Requires the current user or owner password.
#[tauri::command]
pub async fn decrypt_pdf(
    input: String,
    output: String,
    password: String,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        decrypt_document(Path::new(&input), Path::new(&output), &password)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// 16 cryptographically secure random bytes for PDF File ID using OS entropy.
fn random_file_id() -> Vec<u8> {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut x = nanos ^ ((std::process::id() as u128) << 64);
        for b in buf.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xFF) as u8;
        }
    }
    buf.to_vec()
}

fn encrypt_document(
    input: &Path,
    output: &Path,
    user_password: &str,
    owner_password: &str,
    permissions: EncryptionPermissions,
    algorithm: &str,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    // Its key derivation only knows the letters of Western Europe, and `lopdf`
    // cannot open such a file again, see `load::has_wrong_key`.
    let is_aes128 = algorithm.eq_ignore_ascii_case("aes128");
    if is_aes128 && !(user_password.is_ascii() && owner_password.is_ascii()) {
        return Err(PdfError::Custom(
            "AES-128 parolasında Türkçe harf kullanılamaz. AES-256 seçin veya parolayı değiştirin.".into(),
        ));
    }
    let mut doc = load_pdf(input)?;

    // Encryption requires a file /ID in the trailer; generate one if absent.
    if doc.trailer.get(b"ID").is_err() {
        let id = Object::Array(vec![
            Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
            Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
        ]);
        doc.trailer.set("ID", id);
    }

    // Whoever knows the owner password has all rights. If it were the same as
    // the user password, the restrictions would apply to nobody.
    let restricted = !(permissions.allow_print
        && permissions.allow_copy
        && permissions.allow_modify
        && permissions.allow_annotate);
    let generated: String;
    let owner = if !owner_password.is_empty() {
        owner_password
    } else if restricted {
        generated = random_file_id().iter().map(|byte| format!("{byte:02x}")).collect();
        &generated
    } else {
        user_password
    };

    // Build permissions bitflags
    let mut perms = Permissions::empty();
    perms.insert(Permissions::COPYABLE_FOR_ACCESSIBILITY);
    if permissions.allow_print {
        perms.insert(Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY);
    }
    if permissions.allow_copy {
        perms.insert(Permissions::COPYABLE);
    }
    if permissions.allow_modify {
        perms.insert(Permissions::MODIFIABLE | Permissions::ASSEMBLABLE);
    }
    if permissions.allow_annotate {
        perms.insert(Permissions::ANNOTABLE | Permissions::FILLABLE);
    }

    let state = if is_aes128 {
        let mut crypt_filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
        crypt_filters.insert(b"StdCF".to_vec(), Arc::new(Aes128CryptFilter));
        EncryptionState::try_from(EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password,
            permissions: perms,
        })?
    } else {
        // AES-256 (Revision 5/6 standard handler)
        let mut crypt_filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
        crypt_filters.insert(b"StdCF".to_vec(), Arc::new(Aes256CryptFilter));
        let mut key = [0u8; 32];
        if getrandom::getrandom(&mut key).is_err() {
            let rand_bytes = random_file_id();
            key[..16].copy_from_slice(&rand_bytes);
            key[16..].copy_from_slice(&random_file_id());
        }
        EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters,
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password,
            permissions: perms,
        })?
    };


    let page_count = doc.get_pages().len() as u32;
    doc.encrypt(&state)?;
    doc.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    drop(doc);
    Ok(result)
}

fn decrypt_document(input: &Path, output: &Path, password: &str) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    // A wrong password fails right here.
    let mut doc = load_pdf_bytes(&std::fs::read(input)?, Some(password))?;
    // Detach the encryption, so that the saved file is written plain.
    doc.encryption_state = None;

    let page_count = doc.get_pages().len() as u32;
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

/// Decrypts a password-protected PDF in-memory and returns unlocked PDF bytes
/// for immediate display and editing without writing a decrypted copy to disk.
/// The bytes cross the IPC as a raw body, not as JSON.
#[tauri::command]
pub async fn decrypt_pdf_to_bytes(
    input: String,
    password: String,
) -> Result<tauri::ipc::Response, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut doc = load_pdf_bytes(&std::fs::read(&input)?, Some(&password))?;
        doc.encryption_state = None;
        let mut buf = Vec::new();
        doc.save_to(&mut buf)?;
        Ok(tauri::ipc::Response::new(buf))
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn load_doc_optional_password(path: &Path, password: Option<&str>) -> Result<Document, PdfError> {
    let password = password.filter(|password| !password.is_empty());
    let mut doc = load_pdf_bytes(&std::fs::read(path)?, password)?;
    doc.encryption_state = None;
    Ok(doc)
}

pub(super) fn format_pdf_date(raw: &str) -> String {
    let clean = raw.trim().strip_prefix("D:").unwrap_or(raw.trim());
    let digits: String = clean.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 12 {
        let y = &digits[0..4];
        let m = &digits[4..6];
        let d = &digits[6..8];
        let hh = &digits[8..10];
        let mm = &digits[10..12];
        format!("{}.{}.{} {}:{}", d, m, y, hh, mm)
    } else if digits.len() >= 8 {
        let y = &digits[0..4];
        let m = &digits[4..6];
        let d = &digits[6..8];
        format!("{}.{}.{}", d, m, y)
    } else {
        raw.to_string()
    }
}

pub(super) fn deref_dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a lopdf::Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Reference(id) => doc.get_object(*id).ok().and_then(|o| o.as_dict().ok()),
        _ => None,
    }
}

pub(super) fn obj_to_string(doc: &Document, obj: &Object) -> Option<String> {
    let resolved = match obj {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    match resolved {
        Object::String(bytes, _) => Some(decode_pdf_string(bytes)),
        Object::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

// ============================================================================
// Metadata Inspection & Document Sanitization (İz & Gizli Veri Temizleyici)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct MetadataField {
    pub key: String,
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PdfMetadataReport {
    pub info_fields: Vec<MetadataField>,
    pub has_xmp_metadata: bool,
    pub has_javascript: bool,
    pub embedded_files_count: u32,
    pub annotations_count: u32,
    pub form_fields_count: u32,
    pub has_signatures: bool,
    pub signature_count: u32,
}

#[tauri::command]
pub async fn inspect_pdf_metadata(
    input: String,
    password: Option<String>,
) -> Result<PdfMetadataReport, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        inspect_metadata_sync(Path::new(&input), password.as_deref())
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

#[tauri::command]
pub async fn sanitize_pdf(
    input: String,
    output: String,
    password: Option<String>,
    remove_annotations: bool,
    flatten_forms: bool,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        sanitize_document_sync(
            Path::new(&input),
            Path::new(&output),
            password.as_deref(),
            remove_annotations,
            flatten_forms,
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn metadata_label_tr(key: &str) -> String {
    match key {
        "Title" => "Başlık".to_string(),
        "Author" => "Yazar".to_string(),
        "Subject" => "Konu".to_string(),
        "Keywords" => "Anahtar Kelimeler".to_string(),
        "Creator" => "Oluşturan Uygulama".to_string(),
        "Producer" => "PDF Üreticisi".to_string(),
        "CreationDate" => "Oluşturma Tarihi".to_string(),
        "ModDate" => "Son Değiştirme Tarihi".to_string(),
        "Trapped" => "Trapped".to_string(),
        other => other.to_string(),
    }
}

fn inspect_metadata_sync(
    path: &Path,
    password: Option<&str>,
) -> Result<PdfMetadataReport, PdfError> {
    let doc = load_doc_optional_password(path, password)?;
    let mut info_fields = Vec::new();

    if let Ok(info_obj) = doc.trailer.get(b"Info") {
        if let Some(info_dict) = deref_dict(&doc, info_obj) {
            for (k_bytes, val_obj) in info_dict.iter() {
                let key = String::from_utf8_lossy(k_bytes).into_owned();
                if let Some(mut val) = obj_to_string(&doc, val_obj) {
                    if (key == "CreationDate" || key == "ModDate") && !val.trim().is_empty() {
                        val = format_pdf_date(&val);
                    }
                    if !val.trim().is_empty() {
                        info_fields.push(MetadataField {
                            label: metadata_label_tr(&key),
                            key,
                            value: val,
                        });
                    }
                }
            }
        }
    }

    let has_xmp_metadata = doc.catalog().is_ok_and(|catalog| catalog.has(b"Metadata"));
    let (mut has_javascript, mut embedded_files_count, mut signature_count) = (false, 0, 0);
    for object in doc.objects.values() {
        visit_dictionaries(object, &mut |dict| {
            has_javascript |= is_script(dict);
            embedded_files_count += u32::from(dict.has(b"EF"));
            let signed = dict.has_type(b"Sig") || (dict.has(b"ByteRange") && dict.has(b"Contents"));
            signature_count += u32::from(signed);
        });
    }
    let (mut annotations_count, mut form_fields_count) = (0, 0);
    for page_id in doc.page_iter() {
        for (_, annotation) in page_annotations(&doc, page_id) {
            match annotation.get(b"Subtype").and_then(Object::as_name) {
                Ok(b"Widget") => form_fields_count += 1,
                Ok(b"Link" | b"Popup") | Err(_) => {}
                Ok(_) => annotations_count += 1,
            }
        }
    }

    Ok(PdfMetadataReport {
        info_fields,
        has_xmp_metadata,
        has_javascript,
        embedded_files_count,
        annotations_count,
        form_fields_count,
        has_signatures: signature_count > 0,
        signature_count,
    })
}

fn is_script(dict: &Dictionary) -> bool {
    dict.get(b"S").and_then(Object::as_name).is_ok_and(|kind| kind == b"JavaScript")
}

/// Calls `visit` for every dictionary written directly inside `object`.
fn visit_dictionaries(object: &Object, visit: &mut impl FnMut(&Dictionary)) {
    let dict = match object {
        Object::Array(items) => return items.iter().for_each(|item| visit_dictionaries(item, visit)),
        Object::Dictionary(dict) => dict,
        Object::Stream(stream) => &stream.dict,
        _ => return,
    };
    visit(dict);
    dict.iter().for_each(|(_, value)| visit_dictionaries(value, visit));
}

/// Removes metadata, embedded files and scripts from an object.
fn scrub(object: &mut Object, scripts: &BTreeSet<ObjectId>) {
    let is_script = |value: &Object| match value {
        Object::Reference(id) => scripts.contains(id),
        Object::Dictionary(dict) => is_script(dict),
        _ => false,
    };
    let (dict, is_stream) = match object {
        Object::Array(items) => {
            items.retain(|item| !is_script(item));
            return items.iter_mut().for_each(|item| scrub(item, scripts));
        }
        Object::Dictionary(dict) => (dict, false),
        Object::Stream(stream) => (&mut stream.dict, true),
        _ => return,
    };
    // Without these it is a list of names, e.g. a font that is called "AF".
    if is_stream || ["Type", "Subtype", "S", "F", "UF"].iter().any(|key| dict.has(key.as_bytes())) {
        for key in ["Metadata", "PieceInfo", "AF", "EF"] {
            dict.remove(key.as_bytes());
        }
    }
    let hidden: Vec<Vec<u8>> =
        dict.iter().filter(|(_, value)| is_script(value)).map(|(key, _)| key.clone()).collect();
    for key in hidden {
        dict.remove(&key);
    }
    dict.iter_mut().for_each(|(_, value)| scrub(value, scripts));
}

/// The annotations of a page with their object ids, if they have one.
fn page_annotations(doc: &Document, page_id: ObjectId) -> Vec<(Option<ObjectId>, &Dictionary)> {
    let annotations = || {
        let annotations = doc.get_dictionary(page_id).ok()?.get(b"Annots").ok()?;
        doc.dereference(annotations).ok()?.1.as_array().ok()
    };
    let resolve = |item| {
        let (id, target) = doc.dereference(item).ok()?;
        Some((id, target.as_dict().ok()?))
    };
    annotations().into_iter().flatten().filter_map(resolve).collect()
}

/// Deletes the annotations of the given subtypes. Their objects go as well:
/// the tag tree or a reply may still refer to them.
fn remove_page_annotations(doc: &mut Document, page_id: ObjectId, unwanted: impl Fn(&[u8]) -> bool) {
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    for (id, annotation) in page_annotations(doc, page_id) {
        let subtype = annotation.get(b"Subtype").and_then(Object::as_name).unwrap_or_default();
        if unwanted(subtype) {
            removed.extend(id);
        } else {
            kept.push(id.map_or_else(|| Object::Dictionary(annotation.clone()), Object::Reference));
        }
    }
    for id in removed {
        doc.objects.remove(&id);
    }
    if let Ok(page) = doc.get_dictionary_mut(page_id) {
        if kept.is_empty() {
            page.remove(b"Annots");
        } else {
            page.set("Annots", kept);
        }
    }
}

/// Makes the current look of the form fields part of the page.
fn draw_form_fields(doc: &mut Document, page_id: ObjectId) -> Result<(), PdfError> {
    let fields: Vec<(ObjectId, Matrix)> = page_annotations(doc, page_id)
        .into_iter()
        .filter_map(|(_, annotation)| appearance_placement(doc, annotation))
        .collect();
    let mut content = String::new();
    for (index, (appearance, [a, b, c, d, e, f])) in fields.into_iter().enumerate() {
        if let Ok(stream) = doc.get_object_mut(appearance).and_then(Object::as_stream_mut) {
            stream.dict.set("Type", "XObject");
            stream.dict.set("Subtype", "Form");
        }
        let name = add_page_resource(doc, page_id, "XObject", &format!("PDFKitField{index}"), appearance)?;
        content += &format!("q {a:.5} {b:.5} {c:.5} {d:.5} {e:.3} {f:.3} cm /{name} Do Q\n");
    }
    if !content.is_empty() {
        append_isolated_content(doc, page_id, &Dictionary::new(), &content)?;
    }
    Ok(())
}

/// Appearance stream of a visible form field and the matrix that puts it into
/// the field's rectangle (ISO 32000-1, 12.5.5).
fn appearance_placement(doc: &Document, field: &Dictionary) -> Option<(ObjectId, Matrix)> {
    const HIDDEN_OR_NO_VIEW: i64 = 0b10_0010;
    let entry = |dict: &Dictionary, key: &[u8]| Some(doc.dereference(dict.get(key).ok()?).ok()?.1.clone());
    let numbers = |value: Object| -> Option<Vec<f64>> {
        value.as_array().ok()?.iter().map(|item| number(doc, item)).collect()
    };
    if entry(field, b"Subtype")?.as_name().ok()? != b"Widget"
        || entry(field, b"F").and_then(|flags| flags.as_i64().ok()).unwrap_or(0) & HIDDEN_OR_NO_VIEW != 0
    {
        return None;
    }
    let appearances = entry(field, b"AP")?;
    let mut normal = appearances.as_dict().ok()?.get(b"N").ok()?.clone();
    if let Ok(states) = doc.dereference(&normal).ok()?.1.as_dict() {
        normal = states.get(entry(field, b"AS")?.as_name().ok()?).ok()?.clone();
    }
    let (Some(id), appearance) = doc.dereference(&normal).ok()? else { return None };
    let appearance = &appearance.as_stream().ok()?.dict;

    let rect: [f64; 4] = numbers(entry(field, b"Rect")?)?.try_into().ok()?;
    let bounds: [f64; 4] = numbers(entry(appearance, b"BBox")?)?.try_into().ok()?;
    let matrix = entry(appearance, b"Matrix")
        .and_then(numbers)
        .and_then(|matrix| Matrix::try_from(matrix).ok())
        .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let [x0, y0, x1, y1] = transform_box(matrix, bounds);
    let (left, right) = (rect[0].min(rect[2]), rect[0].max(rect[2]));
    let (bottom, top) = (rect[1].min(rect[3]), rect[1].max(rect[3]));
    if x1 - x0 < 1e-6 || y1 - y0 < 1e-6 {
        return None;
    }
    let (sx, sy) = ((right - left) / (x1 - x0), (top - bottom) / (y1 - y0));
    Some((id, [sx, 0.0, 0.0, sy, left - x0 * sx, bottom - y0 * sy]))
}

fn sanitize_document_sync(
    input: &Path,
    output: &Path,
    password: Option<&str>,
    remove_annotations: bool,
    flatten_forms: bool,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_doc_optional_password(input, password)?;
    let page_ids: Vec<ObjectId> = doc.page_iter().collect();

    // 1. Document information, scripts that start by themselves, attachments
    doc.trailer.remove(b"Info");
    let names = DictLoc::object(doc.trailer.get(b"Root")?.as_reference()?).child(&doc, b"Names");
    if let Some(names) = names.and_then(|names| names.get_mut(&mut doc)) {
        names.remove(b"JavaScript");
        names.remove(b"EmbeddedFiles");
    }
    let catalog = doc.catalog_mut()?;
    for key in ["SpiderInfo", "Perms", "Legal", "OpenAction", "AA"] {
        catalog.remove(key.as_bytes());
    }
    // PDFKit's own editing data: texts and pictures in editable form. The
    // annotations stay visible but can no longer be changed.
    catalog.remove(b"PDFKit_EditorData");
    catalog.remove(b"PDFKit_OverlayStreams");

    // 2. Annotations
    for page_id in &page_ids {
        if let Ok(page) = doc.get_dictionary_mut(*page_id) {
            page.remove(b"AA");
        }
        if flatten_forms {
            draw_form_fields(&mut doc, *page_id)?;
        }
        remove_page_annotations(&mut doc, *page_id, |subtype| match subtype {
            b"FileAttachment" => true,
            b"Widget" => flatten_forms,
            b"Link" => false,
            _ => remove_annotations,
        });
    }
    if flatten_forms {
        doc.catalog_mut()?.remove(b"AcroForm");
    }

    // 3. The same kinds of data anywhere else, e.g. scripts of form fields or
    //    the camera data of a picture
    let scripts: BTreeSet<ObjectId> = doc
        .objects
        .iter()
        .filter(|(_, object)| object.as_dict().is_ok_and(is_script))
        .map(|(id, _)| *id)
        .collect();
    doc.objects.values_mut().for_each(|object| scrub(object, &scripts));

    // 4. Replace trailer /ID so no document fingerprint persists
    let new_id = Object::Array(vec![
        Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
        Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
    ]);
    doc.trailer.set("ID", new_id);

    let page_count = page_ids.len() as u32;
    prune_unreachable(&mut doc);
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
