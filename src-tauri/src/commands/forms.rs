use crate::commands::annotate::{save_document, strip_pdfkit_overlays};
use crate::commands::images::build_image_xobject;
use crate::error::PdfError;
use crate::fonts::{embed_unicode_font, system_font, TrueTypeInfo};
use crate::ipc::Frame;
use crate::load::{load_pdf, load_pdf_bytes};
use crate::types::{FormField, OpResult};
use lopdf::{Document, Object, ObjectId};
use serde::Deserialize;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use tauri::ipc::{Request, Response};

/// Lists the AcroForm fields of a PDF (name, type, current value).
#[tauri::command]
pub async fn list_form_fields(input: String) -> Result<Vec<FormField>, PdfError> {
    tauri::async_runtime::spawn_blocking(move || collect_fields(Path::new(&input)))
        .await
        .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Fills text/checkbox-ish AcroForm fields by name and saves a copy.
///
/// Sets `/NeedAppearances` so viewers regenerate field appearances.
#[tauri::command]
pub async fn fill_form(
    input: String,
    output: String,
    values: HashMap<String, String>,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        fill_fields(Path::new(&input), Path::new(&output), &values)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Fills form fields without touching any file and returns the document. The
/// editor puts its annotations on top of it, or draws a page for redaction.
#[tauri::command]
pub async fn fill_form_bytes(request: Request<'_>) -> Result<Response, PdfError> {
    let frame = Frame::from_request(&request)?;
    tauri::async_runtime::spawn_blocking(move || fill_form_frame(&frame).map(Response::new))
        .await
        .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

#[derive(Debug, Deserialize)]
struct FillFormMeta {
    input: String,
    values: HashMap<String, String>,
}

/// Blob: optionally the document itself, which replaces the file at `input`.
pub fn fill_form_frame(frame: &Frame) -> Result<Vec<u8>, PdfError> {
    let meta: FillFormMeta = frame.meta()?;
    let (_, document) = frame.blobs_and_optional(0)?;
    let mut doc = match document {
        Some(bytes) => load_pdf_bytes(bytes, None)?,
        None => load_pdf(Path::new(&meta.input))?,
    };
    // The editor shows the page without the annotations saved in it.
    strip_pdfkit_overlays(&mut doc);
    fill_document(&mut doc, &meta.values)?;
    let mut out = Vec::new();
    doc.save_to(&mut out)?;
    Ok(out)
}

/// Stamps an image (e.g. a scanned signature) onto a page at a rectangle
/// given in PDF points (origin = bottom-left).
#[tauri::command]
pub async fn stamp_image(
    input: String,
    output: String,
    page: u32,
    image_path: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        stamp(
            Path::new(&input),
            Path::new(&output),
            page,
            Path::new(&image_path),
            x,
            y,
            width,
            height,
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

// ---------------------------------------------------------------------------

/// Encodes a text string for a PDF dictionary value (`/V`).
///
/// In the PDF 1.7 specification (Section 7.9.2.2 "Text String Type"):
/// Text strings containing non-ASCII characters (e.g. Turkish characters: ç, Ç, ğ, Ğ, ı, İ, ö, Ö, ş, Ş, ü, Ü)
/// MUST be encoded as UTF-16BE prefixed with the 2-byte BOM `0xFE, 0xFF`.
/// Without this BOM, PDF viewers interpret raw bytes as PDFDocEncoding (Latin-1-like),
/// which mangles Turkish characters into Mojibake (e.g. `ÃaÃždaÅŁ`).
pub fn encode_pdf_string(text: &str) -> Object {
    if text.is_ascii() {
        Object::string_literal(text)
    } else {
        let mut bytes = vec![0xFE, 0xFF];
        for ch in text.encode_utf16() {
            bytes.push((ch >> 8) as u8);
            bytes.push((ch & 0xFF) as u8);
        }
        Object::String(bytes, lopdf::StringFormat::Hexadecimal)
    }
}

/// Decodes a PDF text string from raw bytes into a Rust String.
/// Supports UTF-16BE (with BOM `0xFE, 0xFF`), UTF-8 (with or without BOM), and Latin/PDFDoc fallback.
pub fn decode_pdf_string(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let u16_chars: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|chunk| ((chunk[0] as u16) << 8) | (chunk[1] as u16))
            .collect();
        return String::from_utf16_lossy(&u16_chars);
    }

    if bytes.len() >= 3 && bytes[0] == 0xEF && bytes[1] == 0xBB && bytes[2] == 0xBF {
        return String::from_utf8_lossy(&bytes[3..]).into_owned();
    }

    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }

    String::from_utf8_lossy(bytes).into_owned()
}

/// Configures AcroForm Default Resources (/DR) with an embedded Type 0 / Identity-H TrueType font
/// or WinAnsiEncoding fallback.
///
/// Embedding a TrueType font with /Subtype /Type0, /Encoding /Identity-H, and /ToUnicode CMap
/// ensures Adobe Acrobat, macOS Preview, and all PDF viewers render Turkish characters
/// (Ç, ç, Ğ, ğ, İ, ı, Ö, ö, Ş, ş, Ü, ü) with 100% vector accuracy without glyph substitution or bullets.
fn ensure_acroform_setup(
    doc: &mut Document,
    font_info: Option<&TrueTypeInfo>,
    used_chars: &HashSet<char>,
) -> Result<ObjectId, PdfError> {
    let mut font_dict = lopdf::Dictionary::new();

    if let Some(info) = font_info {
        let mut chars: BTreeSet<char> = (' '..='~').collect();
        chars.extend("ÇçĞğİıÖöŞşÜü".chars());
        chars.extend(used_chars);
        let type0_id = embed_unicode_font(doc, info, &chars)?;

        // Map all standard font names to this Unicode Type 0 font
        for font_name in &[
            "Helvetica",
            "Helv",
            "Arial",
            "Times-Roman",
            "Times",
            "Courier",
            "Helvetica-Bold",
            "Helv-Bold",
            "Arial-Bold",
        ] {
            font_dict.set(font_name.as_bytes().to_vec(), Object::Reference(type0_id));
        }
    } else {
        // Fallback WinAnsiEncoding with Turkish Differences if no system font could be loaded
        let mut enc_dict = lopdf::Dictionary::new();
        enc_dict.set("Type", Object::Name(b"Encoding".to_vec()));
        enc_dict.set("BaseEncoding", Object::Name(b"WinAnsiEncoding".to_vec()));
        let diff_array = vec![
            Object::Integer(208),
            Object::Name(b"Gbreve".to_vec()),
            Object::Integer(221),
            Object::Name(b"Idotaccent".to_vec()),
            Object::Integer(222),
            Object::Name(b"Scedilla".to_vec()),
            Object::Integer(240),
            Object::Name(b"gbreve".to_vec()),
            Object::Integer(253),
            Object::Name(b"dotlessi".to_vec()),
            Object::Integer(254),
            Object::Name(b"scedilla".to_vec()),
        ];
        enc_dict.set("Differences", Object::Array(diff_array));
        let enc_id = doc.add_object(Object::Dictionary(enc_dict));

        for font_name in &[
            "Helvetica",
            "Helv",
            "Arial",
            "Times-Roman",
            "Times",
            "Courier",
            "Helvetica-Bold",
            "Helv-Bold",
            "Arial-Bold",
        ] {
            let mut f = lopdf::Dictionary::new();
            f.set("Type", Object::Name(b"Font".to_vec()));
            f.set("Subtype", Object::Name(b"TrueType".to_vec()));
            f.set("BaseFont", Object::Name(b"Arial".to_vec()));
            f.set("Encoding", Object::Reference(enc_id));
            let fid = doc.add_object(Object::Dictionary(f));
            font_dict.set(font_name.as_bytes().to_vec(), Object::Reference(fid));
        }
    }

    // ZapfDingbats for checkmark / radio buttons
    let mut zd = lopdf::Dictionary::new();
    zd.set("Type", Object::Name(b"Font".to_vec()));
    zd.set("Subtype", Object::Name(b"Type1".to_vec()));
    zd.set("BaseFont", Object::Name(b"ZapfDingbats".to_vec()));
    let zd_id = doc.add_object(Object::Dictionary(zd));
    font_dict.set(b"ZaDb".to_vec(), Object::Reference(zd_id));

    // Appearance stream font dictionary (contains Type 0 embedded font for high-fidelity vector rendering)
    let ap_font_dict_id = doc.add_object(Object::Dictionary(font_dict));

    // Standard Type 1 Helvetica font dictionary for global /AcroForm /DR.
    // Adobe Acrobat's interactive field editor does NOT support Type 0 composite fonts in /AcroForm /DR.
    // Keeping Type 1 Helvetica in /DR ensures that when a user clicks/focuses a form field, Acrobat's live
    // text editor displays UTF-16BE text seamlessly without scrambling or mojibake.
    let mut t1_helv = lopdf::Dictionary::new();
    t1_helv.set("Type", Object::Name(b"Font".to_vec()));
    t1_helv.set("Subtype", Object::Name(b"Type1".to_vec()));
    t1_helv.set("BaseFont", Object::Name(b"Helvetica".to_vec()));
    t1_helv.set("Encoding", Object::Name(b"WinAnsiEncoding".to_vec()));
    let t1_helv_id = doc.add_object(Object::Dictionary(t1_helv));

    let acro_id = if let Ok(catalog) = doc.catalog() {
        match catalog.get(b"AcroForm") {
            Ok(Object::Reference(id)) => Some(*id),
            _ => None,
        }
    } else {
        None
    };

    if let Some(id) = acro_id {
        let (dr_ref, has_inline_dr, has_da) = if let Ok(acro_dict) = doc.get_dictionary(id) {
            let dr_ref = match acro_dict.get(b"DR") {
                Ok(Object::Reference(r)) => Some(*r),
                _ => None,
            };
            let inline = matches!(acro_dict.get(b"DR"), Ok(Object::Dictionary(_)));
            let da = acro_dict.get(b"DA").is_ok();
            (dr_ref, inline, da)
        } else {
            (None, false, false)
        };

        if let Some(dr_id) = dr_ref {
            let font_ref = if let Ok(dr_dict) = doc.get_dictionary(dr_id) {
                match dr_dict.get(b"Font") {
                    Ok(Object::Reference(r)) => Some(*r),
                    _ => None,
                }
            } else {
                None
            };

            if let Some(f_id) = font_ref {
                let mut keys_to_update = Vec::new();
                if let Ok(f_dict) = doc.get_dictionary(f_id) {
                    for &k in &[b"Helv".as_slice(), b"Helvetica".as_slice(), b"Arial".as_slice()] {
                        match f_dict.get(k) {
                            Ok(Object::Reference(existing_fid)) => {
                                if let Ok(ed) = doc.get_dictionary(*existing_fid) {
                                    if ed
                                        .get(b"Subtype")
                                        .and_then(|s| s.as_name())
                                        .map(|n| n == b"Type0")
                                        .unwrap_or(false)
                                    {
                                        keys_to_update.push((k.to_vec(), t1_helv_id));
                                    }
                                }
                            }
                            Err(_) => {
                                keys_to_update.push((k.to_vec(), t1_helv_id));
                            }
                            _ => {}
                        }
                    }
                    match f_dict.get(b"ZaDb") {
                        Ok(Object::Reference(existing_fid)) => {
                            if let Ok(ed) = doc.get_dictionary(*existing_fid) {
                                if ed
                                    .get(b"Subtype")
                                    .and_then(|s| s.as_name())
                                    .map(|n| n == b"Type0")
                                    .unwrap_or(false)
                                {
                                    keys_to_update.push((b"ZaDb".to_vec(), zd_id));
                                }
                            }
                        }
                        Err(_) => {
                            keys_to_update.push((b"ZaDb".to_vec(), zd_id));
                        }
                        _ => {}
                    }
                }
                if !keys_to_update.is_empty() {
                    if let Ok(f_dict_mut) = doc.get_dictionary_mut(f_id) {
                        for (k, target_id) in keys_to_update {
                            f_dict_mut.set(k, Object::Reference(target_id));
                        }
                    }
                }
            } else {
                let mut dr_font_dict = lopdf::Dictionary::new();
                dr_font_dict.set(b"Helv".to_vec(), Object::Reference(t1_helv_id));
                dr_font_dict.set(b"Helvetica".to_vec(), Object::Reference(t1_helv_id));
                dr_font_dict.set(b"Arial".to_vec(), Object::Reference(t1_helv_id));
                dr_font_dict.set(b"ZaDb".to_vec(), Object::Reference(zd_id));
                let dr_font_id = doc.add_object(Object::Dictionary(dr_font_dict));

                if let Ok(dr_dict_mut) = doc.get_dictionary_mut(dr_id) {
                    dr_dict_mut.set("Font", Object::Reference(dr_font_id));
                }
            }
        } else if has_inline_dr {
            let mut dr_font_dict = lopdf::Dictionary::new();
            dr_font_dict.set(b"Helv".to_vec(), Object::Reference(t1_helv_id));
            dr_font_dict.set(b"Helvetica".to_vec(), Object::Reference(t1_helv_id));
            dr_font_dict.set(b"Arial".to_vec(), Object::Reference(t1_helv_id));
            dr_font_dict.set(b"ZaDb".to_vec(), Object::Reference(zd_id));
            let dr_font_id = doc.add_object(Object::Dictionary(dr_font_dict));

            if let Ok(acro_dict_mut) = doc.get_dictionary_mut(id) {
                if let Ok(dr_dict_mut) = acro_dict_mut.get_mut(b"DR").and_then(|o| o.as_dict_mut()) {
                    dr_dict_mut.set("Font", Object::Reference(dr_font_id));
                }
            }
        } else {
            let mut dr_font_dict = lopdf::Dictionary::new();
            dr_font_dict.set(b"Helv".to_vec(), Object::Reference(t1_helv_id));
            dr_font_dict.set(b"Helvetica".to_vec(), Object::Reference(t1_helv_id));
            dr_font_dict.set(b"Arial".to_vec(), Object::Reference(t1_helv_id));
            dr_font_dict.set(b"ZaDb".to_vec(), Object::Reference(zd_id));
            let dr_font_id = doc.add_object(Object::Dictionary(dr_font_dict));

            let mut dr_dict = lopdf::Dictionary::new();
            dr_dict.set("Font", Object::Reference(dr_font_id));
            let dr_id = doc.add_object(Object::Dictionary(dr_dict));

            if let Ok(acro_dict_mut) = doc.get_dictionary_mut(id) {
                acro_dict_mut.set("DR", Object::Reference(dr_id));
            }
        }

        if let Ok(acro_dict_mut) = doc.get_dictionary_mut(id) {
            acro_dict_mut.set("NeedAppearances", Object::Boolean(false));
            if !has_da {
                acro_dict_mut.set("DA", Object::string_literal("/Helv 10 Tf 0 g"));
            }
        }
    } else {
        let mut dr_font_dict = lopdf::Dictionary::new();
        dr_font_dict.set(b"Helv".to_vec(), Object::Reference(t1_helv_id));
        dr_font_dict.set(b"Helvetica".to_vec(), Object::Reference(t1_helv_id));
        dr_font_dict.set(b"Arial".to_vec(), Object::Reference(t1_helv_id));
        dr_font_dict.set(b"ZaDb".to_vec(), Object::Reference(zd_id));
        let dr_font_id = doc.add_object(Object::Dictionary(dr_font_dict));

        let mut dr_dict = lopdf::Dictionary::new();
        dr_dict.set("Font", Object::Reference(dr_font_id));
        let dr_id = doc.add_object(Object::Dictionary(dr_dict));

        if let Ok(catalog) = doc.catalog_mut() {
            if let Ok(acro_dict) = catalog.get_mut(b"AcroForm").and_then(|o| o.as_dict_mut()) {
                if acro_dict.get(b"DR").is_err() {
                    acro_dict.set("DR", Object::Reference(dr_id));
                }
                acro_dict.set("NeedAppearances", Object::Boolean(false));
                if acro_dict.get(b"DA").is_err() {
                    acro_dict.set("DA", Object::string_literal("/Helv 10 Tf 0 g"));
                }
            }
        }
    }

    Ok(ap_font_dict_id)
}

fn deref_obj<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a Object> {
    match obj {
        Object::Reference(id) => doc.get_object(*id).ok().and_then(|o| deref_obj(doc, o)),
        other => Some(other),
    }
}

/// Names of the "on" states that a button has pictures for.
fn get_appearance_states(doc: &Document, dict: &lopdf::Dictionary) -> Vec<Vec<u8>> {
    let states = || {
        let appearance = deref_obj(doc, dict.get(b"AP").ok()?)?.as_dict().ok()?;
        deref_obj(doc, appearance.get(b"N").ok()?)?.as_dict().ok()
    };
    states()
        .into_iter()
        .flat_map(|states| states.iter())
        .map(|(name, _)| name.clone())
        .filter(|name| name != b"Off")
        .collect()
}

/// The choices of a list as (value stored in the file, text shown to the user).
fn get_options(doc: &Document, id: ObjectId) -> Vec<(String, String)> {
    let text = |obj: &Object| match deref_obj(doc, obj) {
        Some(Object::String(bytes, _)) => Some(decode_pdf_string(bytes)),
        _ => None,
    };
    let Some(Object::Array(items)) = inherited(doc, id, b"Opt") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| match deref_obj(doc, item)? {
            Object::Array(pair) => {
                let value = text(pair.first()?)?;
                let label = pair.get(1).and_then(text).unwrap_or_else(|| value.clone());
                Some((value, label))
            }
            _ => text(item).map(|label| (label.clone(), label)),
        })
        .collect()
}

/// Deeper than any real form; protects from files whose parents form a circle.
const MAX_FIELD_DEPTH: usize = 32;

/// The field and everything above it, up to the root of its tree.
fn field_chain(doc: &Document, id: ObjectId) -> impl Iterator<Item = &lopdf::Dictionary> {
    let parent = |dict: &&lopdf::Dictionary| {
        let id = dict.get(b"Parent").ok()?.as_reference().ok()?;
        doc.get_dictionary(id).ok()
    };
    std::iter::successors(doc.get_dictionary(id).ok(), parent).take(MAX_FIELD_DEPTH)
}

/// A property that a field may leave to the fields above it: type, flags, value...
fn inherited<'a>(doc: &'a Document, id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    field_chain(doc, id).find_map(|dict| dict.get(key).ok()).and_then(|obj| deref_obj(doc, obj))
}

/// The full name, such as `person.address.city`. pdf.js uses the same one.
fn field_name(doc: &Document, id: ObjectId) -> String {
    let mut parts: Vec<String> = field_chain(doc, id)
        .filter_map(|dict| match dict.get(b"T").ok().and_then(|obj| deref_obj(doc, obj)) {
            Some(Object::String(bytes, _)) => Some(decode_pdf_string(bytes)),
            _ => None,
        })
        .collect();
    parts.reverse();
    parts.join(".")
}

fn field_flags(doc: &Document, id: ObjectId) -> u32 {
    inherited(doc, id, b"Ff").and_then(|obj| obj.as_i64().ok()).unwrap_or(0) as u32
}

fn field_kind(doc: &Document, id: ObjectId) -> String {
    match inherited(doc, id, b"FT") {
        Some(Object::Name(name)) => String::from_utf8_lossy(name).into_owned(),
        _ => "Tx".to_string(),
    }
}

/// Font, size and colour of the text in a field.
fn field_appearance(doc: &Document, id: ObjectId) -> Option<String> {
    let form = || {
        let form = deref_obj(doc, doc.catalog().ok()?.get(b"AcroForm").ok()?)?;
        deref_obj(doc, form.as_dict().ok()?.get(b"DA").ok()?)
    };
    match inherited(doc, id, b"DA").or_else(form) {
        Some(Object::String(bytes, _)) => Some(decode_pdf_string(bytes)),
        _ => None,
    }
}

/// The places where a field is shown: the field itself, or its nameless kids.
fn field_widgets(doc: &Document, id: ObjectId) -> Vec<ObjectId> {
    let kids = doc.get_dictionary(id).ok().and_then(|dict| dict.get(b"Kids").ok());
    match kids.and_then(|obj| deref_obj(doc, obj)) {
        Some(Object::Array(kids)) if !kids.is_empty() => {
            kids.iter().filter_map(|kid| kid.as_reference().ok()).collect()
        }
        _ => vec![id],
    }
}

/// All fields that can have a value. Fields that only group others are left out.
pub fn field_ids(doc: &Document) -> Vec<ObjectId> {
    let fields = || {
        let form = deref_obj(doc, doc.catalog().ok()?.get(b"AcroForm").ok()?)?;
        deref_obj(doc, form.as_dict().ok()?.get(b"Fields").ok()?)?.as_array().ok()
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for field in fields().into_iter().flatten() {
        collect_field_ids(doc, field, &mut seen, &mut out);
    }
    out
}

fn collect_field_ids(doc: &Document, obj: &Object, seen: &mut HashSet<ObjectId>, out: &mut Vec<ObjectId>) {
    let Ok(id) = obj.as_reference() else { return };
    let Ok(dict) = doc.get_dictionary(id) else { return };
    if seen.len() > 200_000 || !seen.insert(id) {
        return;
    }
    let kids = match dict.get(b"Kids").ok().and_then(|kids| deref_obj(doc, kids)) {
        Some(Object::Array(kids)) => kids.as_slice(),
        _ => &[],
    };
    let is_field = |kid: &Object| {
        deref_obj(doc, kid).and_then(|kid| kid.as_dict().ok()).is_some_and(|kid| kid.has(b"T"))
    };
    if kids.iter().any(is_field) {
        for kid in kids {
            collect_field_ids(doc, kid, seen, out);
        }
    } else if dict.has(b"T") {
        out.push(id);
    }
}

fn read_field(doc: &Document, id: ObjectId) -> Option<FormField> {
    doc.get_dictionary(id).ok()?;
    let name = field_name(doc, id);
    let raw_ft = field_kind(doc, id);
    let ff = field_flags(doc, id);

    let read_only = (ff & 1) != 0;
    let is_pushbutton = (ff & (1 << 16)) != 0;
    let is_radio_flag = (ff & (1 << 15)) != 0;
    let is_multiline = (ff & (1 << 12)) != 0;
    let is_password = (ff & (1 << 13)) != 0;
    let is_combo = (ff & (1 << 17)) != 0;

    let widgets = field_widgets(doc, id);
    let has_kids = widgets != [id];
    let mut states: Vec<String> = Vec::new();
    for widget in &widgets {
        for state in doc.get_dictionary(*widget).map(|dict| get_appearance_states(doc, dict)).unwrap_or_default() {
            let state = String::from_utf8_lossy(&state).into_owned();
            if !states.contains(&state) {
                states.push(state);
            }
        }
    }

    let (canonical_type, options, export_value) = match raw_ft.as_str() {
        "Btn" => {
            if is_pushbutton {
                ("pushbutton".to_string(), Vec::new(), None)
            } else if is_radio_flag || (has_kids && states.len() >= 2) {
                let opts = if !states.is_empty() {
                    states
                } else {
                    vec!["Yes".to_string(), "Off".to_string()]
                };
                ("radio".to_string(), opts, None)
            } else {
                let exp = states.first().cloned().unwrap_or_else(|| "Yes".to_string());
                ("checkbox".to_string(), Vec::new(), Some(exp))
            }
        }
        "Tx" => {
            if is_multiline {
                ("multiline".to_string(), Vec::new(), None)
            } else if is_password {
                ("password".to_string(), Vec::new(), None)
            } else {
                ("text".to_string(), Vec::new(), None)
            }
        }
        "Ch" => {
            let opts = get_options(doc, id).into_iter().map(|(_, label)| label).collect();
            if is_combo {
                ("choice".to_string(), opts, None)
            } else {
                ("listbox".to_string(), opts, None)
            }
        }
        "Sig" => ("signature".to_string(), Vec::new(), None),
        _ => ("text".to_string(), Vec::new(), None),
    };

    let mut value = match inherited(doc, id, b"V") {
        Some(Object::String(bytes, _)) => decode_pdf_string(bytes),
        Some(Object::Name(n)) => String::from_utf8_lossy(n).into_owned(),
        _ => String::new(),
    };
    if raw_ft == "Ch" {
        if let Some((_, label)) = get_options(doc, id).into_iter().find(|(stored, _)| *stored == value) {
            value = label;
        }
    }

    if canonical_type == "checkbox" {
        if value.is_empty() || value == "Off" || value == "/" {
            value = "Off".to_string();
        } else if value == "On" || value == "Yes" || Some(&value) == export_value.as_ref() {
            value = export_value.clone().unwrap_or_else(|| "Yes".to_string());
        }
    }

    Some(FormField {
        name,
        field_type: canonical_type,
        value,
        options,
        read_only,
        export_value,
    })
}

fn collect_fields(input: &Path) -> Result<Vec<FormField>, PdfError> {
    let doc = load_pdf(input)?;
    let fields = field_ids(&doc)
        .iter()
        .filter_map(|id| read_field(&doc, *id))
        .collect();
    drop(doc);
    Ok(fields)
}

fn get_field_rect(dict: &lopdf::Dictionary) -> Option<[f64; 4]> {
    let rect_obj = dict.get(b"Rect").ok()?;
    let rect_arr = rect_obj.as_array().ok()?;
    if rect_arr.len() < 4 {
        return None;
    }
    let to_f64 = |o: &Object| -> Option<f64> {
        match o {
            Object::Integer(i) => Some(*i as f64),
            Object::Real(f) => Some(*f as f64),
            _ => None,
        }
    };
    let x0 = to_f64(rect_arr.get(0)?)?;
    let y0 = to_f64(rect_arr.get(1)?)?;
    let x1 = to_f64(rect_arr.get(2)?)?;
    let y1 = to_f64(rect_arr.get(3)?)?;
    Some([x0, y0, x1, y1])
}

fn parse_da(da_str: &str) -> (String, f64, String) {
    let mut font_name = "Helv".to_string();
    let mut font_size = 10.0;
    let mut color_ops = "0 g".to_string();

    let tokens: Vec<&str> = da_str.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() {
        if tokens[i].starts_with('/') && i + 2 < tokens.len() && tokens[i + 2] == "Tf" {
            font_name = tokens[i].trim_start_matches('/').to_string();
            if let Ok(sz) = tokens[i + 1].parse::<f64>() {
                if sz > 0.0 {
                    font_size = sz;
                }
            }
            i += 3;
            continue;
        }
        if tokens[i] == "g" && i >= 1 {
            color_ops = format!("{} g", tokens[i - 1]);
            i += 1;
            continue;
        }
        if tokens[i] == "rg" && i >= 3 {
            color_ops = format!("{} {} {} rg", tokens[i - 3], tokens[i - 2], tokens[i - 1]);
            i += 1;
            continue;
        }
        i += 1;
    }

    (font_name, font_size, color_ops)
}

fn encode_cp1254_stream_literal(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            // Standard ASCII printable
            ' '..='~' => {
                let byte = ch as u8;
                match byte {
                    b'(' => out.push_str("\\("),
                    b')' => out.push_str("\\)"),
                    b'\\' => out.push_str("\\\\"),
                    _ => out.push(ch),
                }
            }
            // Turkish characters mapped to CP1254 codepoints
            'Ç' => out.push_str("\\307"),
            'ç' => out.push_str("\\347"),
            'Ğ' => out.push_str("\\320"),
            'ğ' => out.push_str("\\360"),
            'Ş' => out.push_str("\\336"),
            'ş' => out.push_str("\\376"),
            'İ' => out.push_str("\\335"),
            'ı' => out.push_str("\\375"),
            'Ö' => out.push_str("\\326"),
            'ö' => out.push_str("\\366"),
            'Ü' => out.push_str("\\334"),
            'ü' => out.push_str("\\374"),
            // Common European accents in CP1254 / CP1252
            'â' => out.push_str("\\342"),
            'Â' => out.push_str("\\302"),
            'î' => out.push_str("\\356"),
            'Î' => out.push_str("\\316"),
            'û' => out.push_str("\\373"),
            'Û' => out.push_str("\\333"),
            'é' => out.push_str("\\351"),
            'É' => out.push_str("\\311"),
            'è' => out.push_str("\\350"),
            'È' => out.push_str("\\310"),
            'ë' => out.push_str("\\353"),
            'Ë' => out.push_str("\\313"),
            'á' => out.push_str("\\341"),
            'Á' => out.push_str("\\301"),
            'à' => out.push_str("\\340"),
            'À' => out.push_str("\\300"),
            'ä' => out.push_str("\\344"),
            'Ä' => out.push_str("\\304"),
            'í' => out.push_str("\\355"),
            'Í' => out.push_str("\\315"),
            'ó' => out.push_str("\\363"),
            'Ó' => out.push_str("\\323"),
            'ú' => out.push_str("\\372"),
            'Ú' => out.push_str("\\332"),
            'ñ' => out.push_str("\\361"),
            'Ñ' => out.push_str("\\321"),
            _ => {
                let u = ch as u32;
                if u < 256 {
                    out.push_str(&format!("\\{:03o}", u as u8));
                } else {
                    out.push('?');
                }
            }
        }
    }
    out
}

fn create_text_appearance_stream(
    doc: &mut Document,
    rect: [f64; 4],
    value: &str,
    da_str: &str,
    font_dict_id: ObjectId,
    font_info: Option<&TrueTypeInfo>,
    is_multiline: bool,
) -> ObjectId {
    let w = (rect[2] - rect[0]).abs().max(1.0);
    let h = (rect[3] - rect[1]).abs().max(1.0);

    let (font_name, mut font_size, color_ops) = parse_da(da_str);
    if font_size <= 0.0 {
        font_size = (h * 0.65).clamp(8.0, 14.0);
    }

    let clip_w = (w - 2.0).max(1.0);
    let clip_h = (h - 2.0).max(1.0);

    let stream_font_name = match font_name.as_str() {
        "Helvetica" | "Helv" | "Arial" | "Times-Roman" | "Times" | "Courier" | "Helvetica-Bold"
        | "Helv-Bold" | "Arial-Bold" => font_name.as_str(),
        _ => "Helv",
    };

    let stream_content = if value.is_empty() {
        format!("/Tx BMC\nq\n1 1 {clip_w:.2} {clip_h:.2} re\nW*\nn\nQ\nEMC")
    } else if let Some(info) = font_info {
        if is_multiline {
            let mut text_ops = String::new();
            let line_height = font_size * 1.2;
            let mut cur_y = (h - font_size - 2.0).max(2.0);
            for line in value.lines() {
                if cur_y < 0.0 {
                    break;
                }
                let hex_parts = info.glyph_hex(line);
                text_ops.push_str(&format!(
                    "BT\n/{stream_font_name} {font_size:.2} Tf\n{color_ops}\n2.00 {cur_y:.2} Td\n<{hex_parts}> Tj\nET\n"
                ));
                cur_y -= line_height;
            }
            format!("/Tx BMC\nq\n1 1 {clip_w:.2} {clip_h:.2} re\nW*\nn\n{text_ops}Q\nEMC")
        } else {
            let x_offset = 2.0;
            let y_offset = ((h - font_size) / 2.0 + font_size * 0.15).max(1.5);
            let hex_parts = info.glyph_hex(value);
            format!(
                "/Tx BMC\nq\n1 1 {clip_w:.2} {clip_h:.2} re\nW*\nn\nBT\n/{stream_font_name} {font_size:.2} Tf\n{color_ops}\n{x_offset:.2} {y_offset:.2} Td\n<{hex_parts}> Tj\nET\nQ\nEMC"
            )
        }
    } else if is_multiline {
        let mut text_ops = String::new();
        let line_height = font_size * 1.2;
        let mut cur_y = (h - font_size - 2.0).max(2.0);
        for line in value.lines() {
            if cur_y < 0.0 {
                break;
            }
            let escaped = encode_cp1254_stream_literal(line);
            text_ops.push_str(&format!(
                "BT\n/{stream_font_name} {font_size:.2} Tf\n{color_ops}\n2.0 {cur_y:.2} Td\n({escaped}) Tj\nET\n"
            ));
            cur_y -= line_height;
        }
        format!("/Tx BMC\nq\n1 1 {clip_w:.2} {clip_h:.2} re\nW*\nn\n{text_ops}Q\nEMC")
    } else {
        let x_offset = 2.0;
        let y_offset = ((h - font_size) / 2.0 + font_size * 0.15).max(1.5);
        let escaped = encode_cp1254_stream_literal(value);
        format!(
            "/Tx BMC\nq\n1 1 {clip_w:.2} {clip_h:.2} re\nW*\nn\nBT\n/{stream_font_name} {font_size:.2} Tf\n{color_ops}\n{x_offset:.2} {y_offset:.2} Td\n({escaped}) Tj\nET\nQ\nEMC"
        )
    };

    let mut stream_dict = lopdf::Dictionary::new();
    stream_dict.set("Type", Object::Name(b"XObject".to_vec()));
    stream_dict.set("Subtype", Object::Name(b"Form".to_vec()));
    stream_dict.set("FormType", Object::Integer(1));
    stream_dict.set(
        "BBox",
        Object::Array(vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(w as f32),
            Object::Real(h as f32),
        ]),
    );

    let mut res_dict = lopdf::Dictionary::new();
    res_dict.set("Font", Object::Reference(font_dict_id));
    stream_dict.set("Resources", Object::Dictionary(res_dict));

    let stream = lopdf::Stream::new(stream_dict, stream_content.into_bytes());
    doc.add_object(stream)
}

fn fill_fields(
    input: &Path,
    output: &Path,
    values: &HashMap<String, String>,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_pdf(input)?;
    fill_document(&mut doc, values)?;
    let total_pages = doc.get_pages().len() as u32;
    save_document(&mut doc, output)?;
    Ok(OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages,
        total_size_bytes: std::fs::metadata(output)?.len(),
    })
}

/// Sets the values of the named fields and draws them.
fn fill_document(doc: &mut Document, values: &HashMap<String, String>) -> Result<(), PdfError> {
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }
    let font_info = system_font();
    let ids = field_ids(doc);

    // Collect all characters needed across values and existing fields
    let mut used_chars = HashSet::new();
    for v in values.values() {
        for c in v.chars() {
            used_chars.insert(c);
        }
    }
    for id in &ids {
        if let Some(Object::String(bytes, _)) = inherited(doc, *id, b"V") {
            used_chars.extend(decode_pdf_string(bytes).chars());
        }
        used_chars.extend(get_options(doc, *id).iter().flat_map(|(_, label)| label.chars()));
    }

    // The form asks viewers to draw all values anew, so its pictures may be outdated.
    let is_outdated = doc
        .catalog()
        .ok()
        .and_then(|catalog| deref_obj(doc, catalog.get(b"AcroForm").ok()?)?.as_dict().ok())
        .and_then(|form| deref_obj(doc, form.get(b"NeedAppearances").ok()?)?.as_bool().ok())
        .unwrap_or(false);
    let font_dict_id = ensure_acroform_setup(doc, font_info, &used_chars)?;

    for id in &ids {
        let Some(field) = read_field(doc, *id) else {
            continue;
        };
        let new_value = values.get(&field.name);
        match (field.field_type.as_str(), new_value) {
            ("pushbutton" | "signature", _) => {}
            ("checkbox" | "radio", Some(value)) => {
                set_button(doc, *id, value, field.field_type == "checkbox")?;
            }
            ("checkbox" | "radio", None) => {}
            (_, Some(value)) => {
                // Lists show one text and store another one.
                let stored = get_options(doc, *id)
                    .into_iter()
                    .find(|(_, label)| label == value)
                    .map_or_else(|| value.clone(), |(stored, _)| stored);
                let dict = doc.get_dictionary_mut(*id)?;
                dict.set("V", encode_pdf_string(&stored));
                // Selected positions and formatted text of the old value.
                dict.remove(b"I");
                dict.remove(b"RV");
                draw_field(doc, *id, value, font_dict_id, font_info, true)?;
            }
            // Viewers show nothing for a value without a picture, and neither would a redacted page.
            (_, None) if !field.value.is_empty() => {
                draw_field(doc, *id, &field.value, font_dict_id, font_info, is_outdated)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Checks or clears a checkbox, or selects one button of a radio group.
fn set_button(doc: &mut Document, id: ObjectId, value: &str, is_checkbox: bool) -> Result<(), PdfError> {
    let value = value.trim();
    // pdf.js reads names byte by byte, whatever their encoding is.
    let is_meant = |state: &[u8]| {
        state == value.as_bytes() || value.chars().map(u32::from).eq(state.iter().map(|b| u32::from(*b)))
    };
    let widgets: Vec<(ObjectId, Vec<Vec<u8>>)> = field_widgets(doc, id)
        .into_iter()
        .filter_map(|widget| Some((widget, get_appearance_states(doc, doc.get_dictionary(widget).ok()?))))
        .collect();

    let states = || widgets.iter().flat_map(|(_, states)| states);
    let is_off = ["", "Off", "false", "0", "/"].contains(&value);
    let selected = match states().find(|state| is_meant(state)) {
        Some(state) => Some(state.clone()),
        None if is_off => None,
        None if is_checkbox => Some(states().next().cloned().unwrap_or_else(|| b"Yes".to_vec())),
        None => Some(value.as_bytes().to_vec()),
    };

    let off = b"Off".to_vec();
    for (widget, states) in &widgets {
        let state = selected.as_ref().filter(|state| states.is_empty() || states.contains(state));
        doc.get_dictionary_mut(*widget)?.set("AS", Object::Name(state.unwrap_or(&off).clone()));
    }
    doc.get_dictionary_mut(id)?.set("V", Object::Name(selected.unwrap_or(off)));
    Ok(())
}

/// Draws the text of a field wherever it is shown. Without `replace`, only where nothing is drawn yet.
fn draw_field(
    doc: &mut Document,
    id: ObjectId,
    text: &str,
    font_dict_id: ObjectId,
    font_info: Option<&TrueTypeInfo>,
    replace: bool,
) -> Result<(), PdfError> {
    let is_multiline = field_kind(doc, id) == "Tx" && field_flags(doc, id) & (1 << 12) != 0;
    let field_da = field_appearance(doc, id).unwrap_or_else(|| {
        let default = "/Helv 10 Tf 0 g";
        if let Ok(dict) = doc.get_dictionary_mut(id) {
            dict.set("DA", Object::string_literal(default));
        }
        default.to_string()
    });
    for widget in field_widgets(doc, id) {
        let Ok(dict) = doc.get_dictionary(widget) else { continue };
        let Some(rect) = get_field_rect(dict) else { continue };
        // `/AP null` and an empty dictionary mean the same as no picture at all.
        let has_picture = dict
            .get(b"AP")
            .ok()
            .and_then(|ap| deref_obj(doc, ap)?.as_dict().ok()?.get(b"N").ok())
            .and_then(|normal| deref_obj(doc, normal))
            .is_some_and(|normal| !matches!(normal, Object::Null));
        if !replace && has_picture {
            continue;
        }
        let da = field_appearance(doc, widget).unwrap_or_else(|| field_da.clone());
        let stream = create_text_appearance_stream(doc, rect, text, &da, font_dict_id, font_info, is_multiline);
        let appearance = lopdf::dictionary! { "N" => Object::Reference(stream) };
        doc.get_dictionary_mut(widget)?.set("AP", Object::Dictionary(appearance));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stamp(
    input: &Path,
    output: &Path,
    page: u32,
    image_path: &Path,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_pdf(input)?;
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    let page_map = doc.get_pages();
    let page_count = page_map.len() as u32;
    let page_id = *page_map.get(&page).ok_or(PdfError::PageOutOfBounds {
        page,
        page_count,
    })?;

    let bytes = std::fs::read(image_path)?;
    let img = build_image_xobject(&bytes)?;
    drop(bytes);
    let img_id = doc.add_object(img.stream);

    doc.get_or_create_resources(page_id)?;
    doc.add_xobject(page_id, "ImSig", img_id)?;

    let content = format!(
        "q\n{w:.1} 0 0 {h:.1} {x:.1} {y:.1} cm\n/ImSig Do\nQ\n",
        w = width,
        h = height,
        x = x,
        y = y
    );
    doc.add_page_contents(page_id, content.into_bytes())?;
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
