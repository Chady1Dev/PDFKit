//! Shared low-level PDF helpers used by several command modules.

use crate::error::PdfError;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::HashSet;

/// Page-tree attributes a leaf page may inherit from its ancestors.
pub const INHERITABLE_KEYS: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];

/// Page-tree depth guard: real trees are a handful of levels deep, a cyclic
/// `/Parent` chain in a damaged file must not hang the app.
const MAX_TREE_DEPTH: usize = 256;

/// Walks up the page tree from `start` looking for `key`, returning the first
/// value found (dereferenced enough to be directly usable).
pub fn inherited_value(doc: &Document, start: ObjectId, key: &[u8]) -> Option<Object> {
    let mut current = Some(start);
    for _ in 0..MAX_TREE_DEPTH {
        let dict = doc.get_dictionary(current?).ok()?;
        if let Ok(value) = dict.get(key) {
            return Some(value.clone());
        }
        current = dict
            .get(b"Parent")
            .ok()
            .and_then(|p| p.as_reference().ok());
    }
    None
}

/// Copies every missing inheritable attribute from the page-tree ancestors
/// down into the leaf page dictionary. Required before re-parenting a page
/// to a different Pages node.
pub fn materialize_inherited(doc: &mut Document, page_id: ObjectId) -> Result<(), PdfError> {
    for key in INHERITABLE_KEYS {
        let needs_copy = match doc.get_dictionary(page_id) {
            Ok(dict) => dict.get(key).is_err(),
            Err(_) => false,
        };
        if needs_copy {
            if let Some(value) = inherited_value(doc, page_id, key) {
                doc.get_dictionary_mut(page_id)?.set(key, value);
            }
        }
    }
    Ok(())
}

/// Numeric value of a direct or indirect PDF number.
pub fn number(doc: &Document, value: &Object) -> Option<f64> {
    match doc.dereference(value).ok()?.1 {
        Object::Integer(n) => Some(*n as f64),
        Object::Real(n) => Some(f64::from(*n)),
        _ => None,
    }
}

/// Reads a (possibly inherited, possibly indirect) page box as stored.
fn raw_box(doc: &Document, page_id: ObjectId, key: &[u8]) -> Option<[f64; 4]> {
    let value = inherited_value(doc, page_id, key)?;
    let (_, resolved) = doc.dereference(&value).ok()?;
    let items = resolved.as_array().ok()?;
    if items.len() < 4 {
        return None;
    }
    let mut out = [0.0; 4];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = number(doc, item)?;
    }
    Some(out)
}

/// Page box with ordered corners, or `None` when absent, malformed or empty.
pub fn page_box(doc: &Document, page_id: ObjectId, key: &[u8]) -> Option<[f64; 4]> {
    let [x0, y0, x1, y1] = raw_box(doc, page_id, key)?;
    let rect = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    (rect[2] > rect[0] && rect[3] > rect[1]).then_some(rect)
}

const LETTER: [f64; 4] = [0.0, 0.0, 612.0, 792.0];

/// Returns the effective MediaBox of a page as `[x0, y0, x1, y1]`,
/// honoring inheritance. Defaults to US Letter when absent.
pub fn media_box(doc: &Document, page_id: ObjectId) -> [f64; 4] {
    raw_box(doc, page_id, b"MediaBox").unwrap_or(LETTER)
}

/// PDF transformation matrix `[a b c d e f]`.
pub type Matrix = [f64; 6];

/// `first` applied before `second` (PDF row-vector convention: first x second).
pub fn concat(first: Matrix, second: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = first;
    let [ma, mb, mc, md, me, mf] = second;
    [
        a * ma + b * mc,
        a * mb + b * md,
        c * ma + d * mc,
        c * mb + d * md,
        e * ma + f * mc + me,
        e * mb + f * md + mf,
    ]
}

/// Bounding box `[x0, y0, x1, y1]` of a transformed rectangle.
pub fn transform_box([a, b, c, d, e, f]: Matrix, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
    let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)];
    let points = corners.map(|(x, y)| (a * x + c * y + e, b * x + d * y + f));
    points.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |bounds, (x, y)| {
        [bounds[0].min(*x), bounds[1].min(*y), bounds[2].max(*x), bounds[3].max(*y)]
    })
}

/// The page the way a viewer shows it: the CropBox (clipped to the MediaBox)
/// turned by `/Rotate` and scaled by `/UserUnit`. Mirrors pdf.js' viewport,
/// which is what the editor measures its coordinates against.
#[derive(Debug, Clone, Copy)]
pub struct PageView {
    rect: [f64; 4],
    rotate: i64,
    user_unit: f64,
}

impl PageView {
    pub fn of(doc: &Document, page_id: ObjectId) -> Self {
        let media = page_box(doc, page_id, b"MediaBox").unwrap_or(LETTER);
        let crop = page_box(doc, page_id, b"CropBox").unwrap_or(media);
        let clipped = [
            crop[0].max(media[0]),
            crop[1].max(media[1]),
            crop[2].min(media[2]),
            crop[3].min(media[3]),
        ];
        let rect = if clipped[2] > clipped[0] && clipped[3] > clipped[1] {
            clipped
        } else {
            media
        };
        let rotate = inherited_value(doc, page_id, b"Rotate")
            .and_then(|v| number(doc, &v))
            .map(|v| v as i64)
            .filter(|v| v % 90 == 0)
            .unwrap_or(0)
            .rem_euclid(360);
        let user_unit = doc
            .get_dictionary(page_id)
            .and_then(|d| d.get(b"UserUnit"))
            .ok()
            .and_then(|v| number(doc, v))
            .filter(|v| *v > 0.0)
            .unwrap_or(1.0);
        Self { rect, rotate, user_unit }
    }

    /// Displayed page size (after rotation) in points.
    pub fn size(&self) -> (f64, f64) {
        let w = (self.rect[2] - self.rect[0]) * self.user_unit;
        let h = (self.rect[3] - self.rect[1]) * self.user_unit;
        if self.rotate % 180 == 0 {
            (w, h)
        } else {
            (h, w)
        }
    }

    /// Maps displayed page space (origin bottom-left, y up) to user space.
    pub fn to_user_space(&self) -> Matrix {
        let [x0, y0, x1, y1] = self.rect;
        let s = 1.0 / self.user_unit;
        match self.rotate {
            90 => [0.0, s, -s, 0.0, x1, y0],
            180 => [-s, 0.0, 0.0, -s, x1, y1],
            270 => [0.0, -s, s, 0.0, x0, y1],
            _ => [s, 0.0, 0.0, s, x0, y0],
        }
    }
}

/// Address of a dictionary inside the document: an indirect object plus the
/// chain of inline dictionaries below it. Lets shared resource dictionaries be
/// compared and edited no matter how they are nested.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DictLoc {
    pub id: ObjectId,
    path: Vec<Vec<u8>>,
}

fn object_dict(object: &Object) -> Option<&Dictionary> {
    match object {
        Object::Dictionary(dict) => Some(dict),
        Object::Stream(stream) => Some(&stream.dict),
        _ => None,
    }
}

impl DictLoc {
    /// The dictionary (or stream dictionary) stored as indirect object `id`.
    pub fn object(id: ObjectId) -> Self {
        Self { id, path: Vec::new() }
    }

    pub fn get<'a>(&self, doc: &'a Document) -> Option<&'a Dictionary> {
        let mut dict = object_dict(doc.get_object(self.id).ok()?)?;
        for key in &self.path {
            dict = dict.get(key).ok()?.as_dict().ok()?;
        }
        Some(dict)
    }

    pub fn get_mut<'a>(&self, doc: &'a mut Document) -> Option<&'a mut Dictionary> {
        let mut dict = match doc.get_object_mut(self.id).ok()? {
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &mut stream.dict,
            _ => return None,
        };
        for key in &self.path {
            dict = dict.get_mut(key).ok()?.as_dict_mut().ok()?;
        }
        Some(dict)
    }

    /// Location of the dictionary stored under `key`, following references.
    pub fn child(&self, doc: &Document, key: &[u8]) -> Option<DictLoc> {
        let value = self.get(doc)?.get(key).ok()?;
        match doc.dereference(value).ok()? {
            (Some(id), target) => object_dict(target).map(|_| DictLoc::object(id)),
            (None, Object::Dictionary(_)) => {
                let mut path = self.path.clone();
                path.push(key.to_vec());
                Some(DictLoc { id: self.id, path })
            }
            _ => None,
        }
    }

    /// Like [`DictLoc::child`], creating an empty dictionary when missing.
    fn child_or_insert(&self, doc: &mut Document, key: &[u8]) -> Option<DictLoc> {
        if let Some(found) = self.child(doc, key) {
            return Some(found);
        }
        self.get_mut(doc)?.set(key, Dictionary::new());
        self.child(doc, key)
    }
}

/// Resource dictionary in effect for a page, honoring inheritance.
pub fn page_resources(doc: &Document, page_id: ObjectId) -> Option<DictLoc> {
    let mut current = page_id;
    for _ in 0..MAX_TREE_DEPTH {
        let dict = doc.get_dictionary(current).ok()?;
        if dict.has(b"Resources") {
            return DictLoc::object(current).child(doc, b"Resources");
        }
        current = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

/// Registers `target` in the page's resources under `category` ("Font",
/// "XObject", "ExtGState", …) and returns the name to use in the content.
///
/// Inherited resources are materialized first so the page keeps its own fonts
/// and images, shared or indirect dictionaries are updated in place, and an
/// existing entry of the document is never overwritten: when `preferred` is
/// already taken by another object a numeric suffix is added.
pub fn add_page_resource(
    doc: &mut Document,
    page_id: ObjectId,
    category: &str,
    preferred: &str,
    target: ObjectId,
) -> Result<String, PdfError> {
    materialize_inherited(doc, page_id)?;
    let entries_loc = DictLoc::object(page_id)
        .child_or_insert(doc, b"Resources")
        .and_then(|res| res.child_or_insert(doc, category.as_bytes()));
    let entries = entries_loc
        .as_ref()
        .and_then(|loc| loc.get_mut(doc))
        .ok_or_else(|| PdfError::Custom("Sayfa kaynakları güncellenemedi.".into()))?;

    let mut name = preferred.to_string();
    let mut suffix = 1;
    loop {
        match entries.get(name.as_bytes()) {
            Err(_) => break,
            Ok(Object::Reference(id)) if *id == target => return Ok(name),
            Ok(_) => {
                name = format!("{preferred}_{suffix}");
                suffix += 1;
            }
        }
    }
    entries.set(name.as_bytes().to_vec(), Object::Reference(target));
    Ok(name)
}

pub const PDFKIT_FONT_NAME: &str = "PK_Font";

/// Returns the document's plain WinAnsi Helvetica font object, creating it once.
pub fn helvetica_font(doc: &mut Document) -> ObjectId {
    let font = Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Font".to_vec())),
        ("Subtype", Object::Name(b"Type1".to_vec())),
        ("BaseFont", Object::Name(b"Helvetica".to_vec())),
        ("Encoding", Object::Name(b"WinAnsiEncoding".to_vec())),
    ]);
    let existing = doc
        .objects
        .iter()
        .find(|(_, object)| matches!(object, Object::Dictionary(dict) if *dict == font))
        .map(|(id, _)| *id);
    existing.unwrap_or_else(|| doc.add_object(font))
}

/// Ensures a WinAnsi Helvetica base-14 font is registered in the page's
/// resources under `PK_Font`, leaving every font of the document untouched.
pub fn ensure_helvetica(doc: &mut Document, page_id: ObjectId) -> Result<(), PdfError> {
    let registered = page_resources(doc, page_id)
        .and_then(|res| res.child(doc, b"Font"))
        .and_then(|fonts| fonts.child(doc, PDFKIT_FONT_NAME.as_bytes()))
        .is_some();
    if !registered {
        let font_id = helvetica_font(doc);
        add_page_resource(doc, page_id, "Font", PDFKIT_FONT_NAME, font_id)?;
    }
    Ok(())
}

/// Appends the id of every object that `value` refers to directly.
pub fn collect_references(value: &Object, out: &mut Vec<ObjectId>) {
    match value {
        Object::Reference(id) => out.push(*id),
        Object::Array(items) => items.iter().for_each(|v| collect_references(v, out)),
        Object::Dictionary(dict) => dict.iter().for_each(|(_, v)| collect_references(v, out)),
        Object::Stream(stream) => stream.dict.iter().for_each(|(_, v)| collect_references(v, out)),
        _ => {}
    }
}

/// Removes every object that cannot be reached from the trailer.
/// (`Document::prune_objects` is quadratic and crawls on large files.)
pub fn prune_unreachable(doc: &mut Document) {
    let mut pending = Vec::new();
    doc.trailer.iter().for_each(|(_, v)| collect_references(v, &mut pending));
    let mut seen = HashSet::new();
    while let Some(id) = pending.pop() {
        if seen.insert(id) {
            if let Some(object) = doc.objects.get(&id) {
                collect_references(object, &mut pending);
            }
        }
    }
    doc.objects.retain(|id, _| seen.contains(id));
}

/// Resource categories addressed by name from content streams.
pub const NAMED_RESOURCES: [&[u8]; 6] =
    [b"XObject", b"Font", b"ExtGState", b"Pattern", b"Shading", b"Properties"];

/// What a content stream refers to and which graphics state it leaves behind.
#[derive(Debug, Default)]
pub struct ContentScan {
    /// Names used per category, in [`NAMED_RESOURCES`] order.
    pub names: [HashSet<Vec<u8>>; 6],
    /// `q` operators that were never closed.
    open_saves: usize,
    /// The CTM, clip or text state is changed outside of any `q … Q` pair.
    leaks_state: bool,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | 0x0C | 0)
}

fn is_delimiter(byte: u8) -> bool {
    is_space(byte) || matches!(byte, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

/// Tolerant scanner for content streams. It never gives up on damaged input,
/// so one bad operand cannot hide the resources used by the rest of a page.
pub fn scan_content(data: &[u8]) -> ContentScan {
    let mut scan = ContentScan::default();
    // Top-level operands since the last operator; only names matter.
    let mut operands: Vec<Option<Vec<u8>>> = Vec::new();
    let mut nesting = 0usize;
    let mut i = 0;

    while i < data.len() {
        match data[i] {
            b'%' => {
                while i < data.len() && data[i] != b'\n' && data[i] != b'\r' {
                    i += 1;
                }
            }
            b'(' => {
                let mut depth = 0usize;
                while i < data.len() {
                    match data[i] {
                        b'\\' => i += 1,
                        b'(' => depth += 1,
                        b')' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
                if nesting == 0 {
                    operands.push(None);
                }
            }
            b'<' if data.get(i + 1) == Some(&b'<') => {
                if nesting == 0 {
                    operands.push(None);
                }
                nesting += 1;
                i += 2;
            }
            b'>' if data.get(i + 1) == Some(&b'>') => {
                nesting = nesting.saturating_sub(1);
                i += 2;
            }
            b'<' => {
                while i < data.len() && data[i] != b'>' {
                    i += 1;
                }
                i += 1;
                if nesting == 0 {
                    operands.push(None);
                }
            }
            b'[' => {
                if nesting == 0 {
                    operands.push(None);
                }
                nesting += 1;
                i += 1;
            }
            b']' => {
                nesting = nesting.saturating_sub(1);
                i += 1;
            }
            b'/' => {
                i += 1;
                let mut name = Vec::new();
                while i < data.len() && !is_delimiter(data[i]) {
                    let hex = (data[i] == b'#')
                        .then(|| data.get(i + 1..i + 3))
                        .flatten()
                        .and_then(|pair| std::str::from_utf8(pair).ok())
                        .and_then(|pair| u8::from_str_radix(pair, 16).ok());
                    match hex {
                        Some(byte) => {
                            name.push(byte);
                            i += 3;
                        }
                        None => {
                            name.push(data[i]);
                            i += 1;
                        }
                    }
                }
                if nesting == 0 {
                    operands.push(Some(name));
                }
            }
            byte if is_delimiter(byte) => i += 1,
            _ => {
                let start = i;
                while i < data.len() && !is_delimiter(data[i]) {
                    i += 1;
                }
                let token = &data[start..i];
                if token[0].is_ascii_digit() || matches!(token[0], b'+' | b'-' | b'.') {
                    if nesting == 0 {
                        operands.push(None);
                    }
                    continue;
                }
                if matches!(token, b"true" | b"false" | b"null") {
                    if nesting == 0 {
                        operands.push(None);
                    }
                    continue;
                }
                // An operator always ends its operands: resynchronize here even
                // if an array or dictionary was left open.
                nesting = 0;
                scan.apply(token, &operands);
                operands.clear();
                if token == b"ID" {
                    i = end_of_inline_image(data, i);
                }
            }
        }
    }
    scan
}

impl ContentScan {
    fn apply(&mut self, operator: &[u8], operands: &[Option<Vec<u8>>]) {
        let category = match operator {
            b"Do" => 0,
            b"Tf" => 1,
            b"gs" => 2,
            b"scn" | b"SCN" => 3,
            b"sh" => 4,
            b"BDC" | b"DP" if operands.len() >= 2 => 5,
            b"q" => {
                self.open_saves += 1;
                return;
            }
            b"Q" => {
                self.open_saves = self.open_saves.saturating_sub(1);
                return;
            }
            b"cm" | b"W" | b"W*" | b"Tc" | b"Tw" | b"Tz" | b"Ts" | b"Tr" => {
                self.leaks_state |= self.open_saves == 0;
                return;
            }
            _ => return,
        };
        self.leaks_state |= operator == b"gs" && self.open_saves == 0;
        // `/Tag /Name BDC`: only the property list is a resource.
        let name = match category {
            1 => operands.iter().flatten().next(),
            _ => operands.last().and_then(Option::as_ref),
        };
        if let Some(name) = name {
            self.names[category].insert(name.clone());
        }
    }
}

/// Skips inline image data starting right after `ID`; returns the offset after
/// the matching `EI`. The data is binary, so `EI` only counts when it stands
/// alone and is followed by something that looks like text again.
fn end_of_inline_image(data: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i + 1 < data.len() {
        let alone = &data[i..i + 2] == b"EI"
            && is_space(data[i - 1])
            && data.get(i + 2).map_or(true, |b| is_space(*b));
        if alone {
            let tail = &data[i + 2..data.len().min(i + 14)];
            if tail.iter().all(|b| is_space(*b) || (0x20..0x7F).contains(b)) {
                return i + 2;
            }
        }
        i += 1;
    }
    data.len()
}

/// Decoded bytes of a content stream, or `None` when they cannot be read.
pub fn decoded_content(stream: &Stream) -> Option<Vec<u8>> {
    if !stream.dict.has(b"Filter") {
        return Some(stream.content.clone());
    }
    stream.filters().ok()?;
    let data = stream.decompressed_content().ok()?;
    // lopdf reports damaged zlib data as an empty success; an empty deflate
    // stream is 8 bytes long, so anything larger did hold content.
    (!data.is_empty() || stream.content.len() <= 8).then_some(data)
}

/// Content stream references of a page, flattening an indirect array.
pub fn page_content_refs(doc: &Document, page_id: ObjectId) -> Vec<ObjectId> {
    let Some(value) = doc
        .get_dictionary(page_id)
        .and_then(|d| d.get(b"Contents"))
        .ok()
    else {
        return Vec::new();
    };
    match doc.dereference(value) {
        Ok((_, Object::Array(items))) => items.iter().filter_map(|v| v.as_reference().ok()).collect(),
        Ok((Some(_), Object::Stream(_))) => value.as_reference().into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Appends a content stream that starts from the page's default graphics state.
///
/// Many generators leave a scaled or flipped CTM (or text settings) behind,
/// which would move anything drawn afterwards. Only in that case the original
/// content is enclosed in `q … Q`. Returns every stream added to the page.
pub fn append_isolated_content(
    doc: &mut Document,
    page_id: ObjectId,
    dict: &Dictionary,
    content: &str,
) -> Result<Vec<ObjectId>, PdfError> {
    let mut refs = page_content_refs(doc, page_id);
    let mut existing = Vec::new();
    for id in &refs {
        if let Ok(stream) = doc.get_object(*id).and_then(Object::as_stream) {
            existing.extend(decoded_content(stream).unwrap_or_default());
            existing.push(b'\n');
        }
    }
    let state = scan_content(&existing);

    let mut added = Vec::new();
    let mut body = String::new();
    if state.leaks_state || state.open_saves > 0 {
        let guard = doc.add_object(Stream::new(dict.clone(), b"q\n".to_vec()));
        refs.insert(0, guard);
        added.push(guard);
        body.push_str(&"Q\n".repeat(state.open_saves + 1));
    }
    body.push_str(content);
    let stream_id = doc.add_object(Stream::new(dict.clone(), body.into_bytes()));
    refs.push(stream_id);
    added.push(stream_id);

    let refs = refs.into_iter().map(Object::Reference).collect();
    doc.get_dictionary_mut(page_id)?.set("Contents", Object::Array(refs));
    Ok(added)
}

/// Escapes a Rust string for use inside a PDF literal string `( ... )` shown
/// with a WinAnsi Helvetica. Latin-1 letters become octal escapes; Turkish
/// letters missing from WinAnsi fall back to their closest base letter.
pub fn escape_pdf_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let mapped = match ch {
            'ğ' => 'g',
            'Ğ' => 'G',
            'ı' => 'i',
            'İ' => 'I',
            'ş' => 's',
            'Ş' => 'S',
            c if (c as u32) > 0xFF => '?',
            c => c,
        };
        match mapped {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(mapped);
            }
            c if c.is_ascii() => out.push(c),
            // A raw char would be written as two UTF-8 bytes and show as mojibake.
            c => out.push_str(&format!("\\{:03o}", c as u32)),
        }
    }
    out
}

/// Validates input/output file paths against:
/// - Empty paths and NUL bytes
/// - NTFS Alternate Data Streams (`file.pdf:hidden`)
/// - Windows reserved device names (`CON`, `NUL`, `COM1`, etc.)
/// - Disallowed file extensions outside `allowed_exts`
pub fn validate_output_path(path: &std::path::Path, allowed_exts: &[&str]) -> Result<(), PdfError> {
    let s = path.to_string_lossy();
    if s.trim().is_empty() || s.contains('\0') {
        return Err(PdfError::Custom("Geçersiz veya boş dosya yolu.".into()));
    }

    let stripped = s
        .strip_prefix(r"\\?\")
        .or_else(|| s.strip_prefix(r"\\.\"))
        .unwrap_or(&s);
    let after_drive = if stripped.as_bytes().get(1) == Some(&b':')
        && stripped.as_bytes().first().map_or(false, |b| b.is_ascii_alphabetic())
    {
        &stripped[2..]
    } else {
        stripped
    };
    if after_drive.contains(':') {
        return Err(PdfError::Custom(
            "Güvenlik kısıtlaması: Geçersiz dosya yolu (ADS).".into(),
        ));
    }

    if let Some(stem) = path.file_stem().and_then(|st| st.to_str()) {
        let upper = stem.trim().to_ascii_uppercase();
        let is_reserved = matches!(
            upper.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        );
        if is_reserved {
            return Err(PdfError::Custom(
                "Güvenlik kısıtlaması: Rezerve edilmiş sistem dosya adı kullanılamaz.".into(),
            ));
        }
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if !allowed_exts.iter().any(|allowed| allowed.eq_ignore_ascii_case(&ext)) {
        return Err(PdfError::Custom(format!(
            "Güvenlik kısıtlaması: Yalnızca .{} uzantılı dosyalara yazma izni vardır.",
            allowed_exts.join(", .")
        )));
    }

    Ok(())
}
