//! Opening PDF files for processing.
//!
//! `lopdf` is strict about the file structure and has one dangerous gap, see
//! [`with_indirect_encryption`]. Commands open their input through this module
//! instead of `Document::load`, so that they either get the whole document or
//! an error the user can act on.

use crate::error::PdfError;
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectStream};
use std::collections::BTreeMap;
use std::path::Path;

/// Reads a file that opens without a password; [`PdfError::Encrypted`] otherwise.
///
/// Files that only restrict printing or editing open with an empty password.
/// `Document::was_encrypted` tells them apart; saving them drops the restriction.
pub fn load_pdf(path: &Path) -> Result<Document, PdfError> {
    load_pdf_bytes(&std::fs::read(path)?, None)
}

/// Like [`load_pdf`]; a password is only needed if the file asks for one.
pub fn load_pdf_bytes(bytes: &[u8], password: Option<&str>) -> Result<Document, PdfError> {
    let open = |bytes: &[u8]| match password {
        Some(password) => Document::load_mem_with_options(bytes, LoadOptions::with_password(password)),
        None => Document::load_mem(bytes),
    };
    let is_readable = |doc: &Document| !doc.trailer.has(b"Encrypt");

    let mut loaded = open(bytes);
    if !loaded.as_ref().is_ok_and(is_readable) {
        if let Some(rewritten) = with_indirect_encryption(bytes) {
            loaded = open(&rewritten);
        }
    }
    let pages = |doc: &Document| doc.page_iter().count();
    match loaded {
        // Without the password the file is returned with nothing in it.
        Ok(doc) if !is_readable(&doc) => Err(PdfError::Encrypted),
        Err(lopdf::Error::InvalidPassword | lopdf::Error::Decryption(_)) => Err(PdfError::WrongPassword),
        Ok(doc) if has_wrong_key(bytes, &doc, password) => Err(PdfError::UnsupportedPassword),
        Ok(doc) if is_complete(&doc) => Ok(doc),
        other => {
            let found = other.as_ref().map_or(0, pages);
            match rebuild(bytes).filter(|doc| pages(doc) > found && is_complete(doc)) {
                Some(rebuilt) => Ok(rebuilt),
                None if found > 0 => Ok(other?),
                None => Err(PdfError::Damaged),
            }
        }
    }
}

/// Whether `lopdf` accepted the password but derived the wrong key from it, so
/// that all content is garbage. In the encryption before AES-256 it does so for
/// the owner password and for a password with letters outside of ASCII.
fn has_wrong_key(bytes: &[u8], doc: &Document, password: Option<&str>) -> bool {
    let (Some(password), Some(state)) = (password, &doc.encryption_state) else { return false };
    if state.revision() > 4 {
        return false;
    }
    let rewritten = with_indirect_encryption(bytes);
    // Without a password this either opens the file, and then the password was
    // not used at all, or leaves the encryption dictionary to check it against.
    match Document::load_mem(rewritten.as_deref().unwrap_or(bytes)) {
        Ok(locked) if locked.is_encrypted() => {
            !password.is_ascii() || locked.authenticate_user_password(password).is_err()
        }
        _ => false,
    }
}

/// Whether the page tree holds as many pages as it claims to.
fn is_complete(doc: &Document) -> bool {
    let found = doc.page_iter().count();
    let claimed = doc
        .catalog()
        .and_then(|catalog| catalog.get(b"Pages"))
        .and_then(|pages| doc.dereference(pages))
        .and_then(|(_, pages)| pages.as_dict())
        .and_then(|pages| pages.get(b"Count"))
        .and_then(Object::as_i64);
    found > 0 && claimed.map_or(true, |count| count == found as i64)
}

/// Moves an encryption dictionary out of the trailer into an object. Returns
/// `None` if there is no need to.
///
/// `lopdf` only understands `/Encrypt 12 0 R`. MuPDF and others write
/// `/Encrypt << … >>`; such a file seems to be unencrypted and empty, and
/// compressing or stamping it "succeeds" with a file that has lost everything.
fn with_indirect_encryption(bytes: &[u8]) -> Option<Vec<u8>> {
    let doc = Document::load_mem(bytes).ok()?;
    let encryption = doc.trailer.get(b"Encrypt").ok().filter(|value| value.as_dict().is_ok())?;
    let id = doc.max_id + 1;

    // Offsets count from the header, which may follow other bytes.
    let start = bytes.windows(5).position(|window| window == b"%PDF-")?;
    let mut out = bytes[start..].to_vec();
    let object_at = out.len() + 1;
    out.extend(format!("\n{id} 0 obj\n").bytes());
    write_value(encryption, &mut out);
    out.extend(b"\nendobj\n");

    let mut trailer = Dictionary::new();
    for key in ["Root", "Info", "ID"] {
        if let Ok(value) = doc.trailer.get(key.as_bytes()) {
            trailer.set(key, value.clone());
        }
    }
    trailer.set("Encrypt", Object::Reference((id, 0)));
    trailer.set("Size", i64::from(id) + 1);
    trailer.set("Prev", doc.xref_start as i64);
    append_xref(&mut out, &BTreeMap::from([(id, (object_at, 0))]), trailer);
    Some(out)
}

/// Appends a cross-reference section for `offsets` (id to offset, generation).
fn append_xref(out: &mut Vec<u8>, offsets: &BTreeMap<u32, (usize, u16)>, trailer: Dictionary) {
    let xref_at = out.len();
    out.extend(b"xref\n");
    for (id, (offset, generation)) in offsets {
        out.extend(format!("{id} 1\n{offset:010} {generation:05} n \n").bytes());
    }
    out.extend(b"trailer\n");
    write_value(&Object::Dictionary(trailer), out);
    out.extend(format!("\nstartxref\n{xref_at}\n%%EOF\n").bytes());
}

/// Writes a value of a trailer or encryption dictionary as PDF source.
fn write_value(value: &Object, out: &mut Vec<u8>) {
    let write_name = |name: &[u8], out: &mut Vec<u8>| {
        out.push(b'/');
        for byte in name {
            if byte.is_ascii_alphanumeric() {
                out.push(*byte);
            } else {
                out.extend(format!("#{byte:02X}").bytes());
            }
        }
    };
    match value {
        Object::Boolean(flag) => out.extend(flag.to_string().bytes()),
        Object::Integer(number) => out.extend(number.to_string().bytes()),
        Object::Real(number) => out.extend(number.to_string().bytes()),
        Object::Name(name) => write_name(name, out),
        Object::String(text, _) => {
            out.push(b'<');
            text.iter().for_each(|byte| out.extend(format!("{byte:02X}").bytes()));
            out.push(b'>');
        }
        Object::Reference((id, generation)) => out.extend(format!("{id} {generation} R").bytes()),
        Object::Array(items) => {
            out.push(b'[');
            for item in items {
                write_value(item, out);
                out.push(b' ');
            }
            out.push(b']');
        }
        Object::Dictionary(dict) => {
            out.extend(b"<<");
            for (key, value) in dict.iter() {
                write_name(key, out);
                out.push(b' ');
                write_value(value, out);
            }
            out.extend(b">>");
        }
        Object::Null | Object::Stream(_) => out.extend(b"null"),
    }
}

/// Opens a file with a broken cross-reference table by looking for its objects,
/// the way viewers do. Encrypted files cannot be read like this.
fn rebuild(bytes: &[u8]) -> Option<Document> {
    if bytes.windows(8).any(|window| window == b"/Encrypt") {
        return None;
    }
    let start = bytes.windows(5).position(|window| window == b"%PDF-")?;
    let mut out = bytes[start..].to_vec();
    let offsets = find_objects(&out);
    let last = *offsets.keys().next_back()?;
    out.push(b'\n');
    let mut trailer = Dictionary::new();
    trailer.set("Size", i64::from(last) + 1);
    append_xref(&mut out, &offsets, trailer);
    let mut doc = Document::load_mem(&out).ok()?;

    // Objects packed into object streams are only listed in the lost table.
    let mut packed = BTreeMap::new();
    for object in doc.objects.values_mut() {
        let Object::Stream(stream) = object else { continue };
        if stream.dict.has_type(b"ObjStm") {
            packed.extend(ObjectStream::new(stream).ok()?.objects);
        }
    }
    for (id, object) in packed {
        doc.max_id = doc.max_id.max(id.0);
        doc.objects.entry(id).or_insert(object);
    }
    let is_catalog = |object: &Object| object.as_dict().is_ok_and(|dict| dict.has_type(b"Catalog"));
    let root = doc.objects.iter().rfind(|(_, object)| is_catalog(object)).map(|(id, _)| *id)?;
    doc.trailer.set("Root", Object::Reference(root));
    Some(doc)
}

/// Offset and generation of every `12 0 obj`; the last one with a number counts.
fn find_objects(bytes: &[u8]) -> BTreeMap<u32, (usize, u16)> {
    /// Reads a number that ends right before `end`; returns it with its start.
    fn number_before(bytes: &[u8], end: usize) -> Option<(u32, usize)> {
        let digits = bytes[..end].iter().rev().take_while(|b| b.is_ascii_digit()).count();
        let text = std::str::from_utf8(&bytes[end - digits..end]).ok()?;
        Some((text.parse().ok()?, end - digits))
    }
    let spaces_before = |end: usize| end - bytes[..end].iter().rev().take_while(|b| b.is_ascii_whitespace()).count();

    let mut found = BTreeMap::new();
    for at in bytes.windows(3).enumerate().filter(|(_, window)| *window == b"obj").map(|(at, _)| at) {
        let object = || {
            let end = Some(spaces_before(at)).filter(|end| *end < at)?;
            let (generation, start) = number_before(bytes, end)?;
            let end = Some(spaces_before(start)).filter(|end| *end < start)?;
            let (id, start) = number_before(bytes, end)?;
            Some((id, (start, u16::try_from(generation).ok()?)))
        };
        found.extend(object());
    }
    found
}
