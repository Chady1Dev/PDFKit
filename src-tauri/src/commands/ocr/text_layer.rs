//! Writes recognised words into a PDF page as invisible, selectable text.

use super::engine::{needs_space, RecognisedPage};
use super::glyphless;
use crate::error::PdfError;
use crate::pdfutil::{inherited_value, materialize_inherited};
use lopdf::content::Content;
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use serde::Serialize;

/// Key in the layer's stream dictionary, and tag of the marked content inside
/// it. The tag survives tools that merge a page's content streams.
const MARKER: &str = "PDFKit_OCR";
const FONT_RESOURCE: &str = "PKOcr";

/// What a page already holds, i.e. whether it still needs recognition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PageText {
    /// Nothing selectable beyond a stamp or page number.
    None,
    /// Real text, or a text layer made by another program.
    Present,
    /// A layer written by this module.
    Layer,
}

// ---------------------------------------------------------------------------
// Page geometry
// ---------------------------------------------------------------------------

/// The part of a page a viewer shows, and how it turns it.
#[derive(Debug, Clone, Copy)]
struct PageFrame {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    rotate: i64,
}

impl PageFrame {
    /// Same rules as pdf.js, which renders the images we recognise: CropBox
    /// clipped to MediaBox, and Letter when the MediaBox is unusable.
    fn of(doc: &Document, page_id: ObjectId) -> Self {
        let media = page_box(doc, page_id, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
        let [x0, y0, x1, y1] = page_box(doc, page_id, b"CropBox")
            .map(|crop| {
                [
                    crop[0].max(media[0]),
                    crop[1].max(media[1]),
                    crop[2].min(media[2]),
                    crop[3].min(media[3]),
                ]
            })
            .filter(|b| b[2] > b[0] && b[3] > b[1])
            .unwrap_or(media);
        let rotate = inherited_value(doc, page_id, b"Rotate")
            .and_then(|v| number(doc, &v))
            .filter(|r| r % 90.0 == 0.0)
            .map_or(0, |r| (r as i64).rem_euclid(360));
        Self { x0, y0, x1, y1, rotate }
    }

    fn area(&self) -> f64 {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }

    /// Width and height as displayed.
    fn shown_size(&self) -> (f64, f64) {
        let (w, h) = (self.x1 - self.x0, self.y1 - self.y0);
        if self.rotate % 180 == 0 { (w, h) } else { (h, w) }
    }

    /// Maps a displayed point (from the top left, y down) to user space.
    fn to_user(self, x: f64, y: f64) -> (f64, f64) {
        match self.rotate {
            90 => (self.x0 + y, self.y0 + x),
            180 => (self.x1 - x, self.y0 + y),
            270 => (self.x1 - y, self.y1 - x),
            _ => (self.x0 + x, self.y1 - y),
        }
    }

    /// Angle, counter-clockwise in user space, at which text must be written to
    /// appear level once the page has been turned.
    fn text_angle(&self) -> f64 {
        (self.rotate as f64).to_radians()
    }
}

fn number(doc: &Document, object: &Object) -> Option<f64> {
    match doc.dereference(object).ok()?.1 {
        Object::Integer(n) => Some(*n as f64),
        Object::Real(n) => Some(f64::from(*n)),
        _ => None,
    }
}

fn page_box(doc: &Document, page_id: ObjectId, key: &[u8]) -> Option<[f64; 4]> {
    let value = inherited_value(doc, page_id, key)?;
    let items = doc.dereference(&value).ok()?.1.as_array().ok()?;
    let mut n = [0.0; 4];
    if items.len() != 4 {
        return None;
    }
    for (slot, item) in n.iter_mut().zip(items) {
        *slot = number(doc, item)?;
    }
    let b = [n[0].min(n[2]), n[1].min(n[3]), n[0].max(n[2]), n[1].max(n[3])];
    (b[2] > b[0] && b[3] > b[1]).then_some(b)
}

// ---------------------------------------------------------------------------
// Inspecting existing pages
// ---------------------------------------------------------------------------

/// On a page that is mostly picture, fewer characters than this are taken for a
/// stamp or a page number rather than for the page's own text.
const STAMP_CHARS: usize = 30;

pub fn inspect_page(doc: &Document, page_id: ObjectId) -> PageText {
    if doc.get_page_contents(page_id).iter().any(|id| is_layer_stream(doc, *id)) {
        return PageText::Layer;
    }
    let mut scan = ContentScan::default();
    let resources = inherited_value(doc, page_id, b"Resources");
    let resources = resources.as_ref().and_then(|r| doc.dereference(r).ok()?.1.as_dict().ok());
    scan.run(doc, &doc.get_page_content(page_id), resources, IDENTITY, 0);

    let mostly_picture = scan.image_area >= PageFrame::of(doc, page_id).area() * 0.5;
    if scan.has_layer {
        PageText::Layer
    } else if scan.chars == 0 || (mostly_picture && scan.chars < STAMP_CHARS) {
        PageText::None
    } else {
        PageText::Present
    }
}

fn is_layer_stream(doc: &Document, id: ObjectId) -> bool {
    doc.get_object(id)
        .and_then(Object::as_stream)
        .is_ok_and(|s| s.dict.has(MARKER.as_bytes()))
}

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn multiply(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

/// Counts shown characters and the area covered by images.
#[derive(Default)]
struct ContentScan {
    chars: usize,
    image_area: f64,
    has_layer: bool,
}

impl ContentScan {
    fn run(&mut self, doc: &Document, data: &[u8], resources: Option<&Dictionary>, base: Matrix, depth: u8) {
        let Ok(content) = Content::decode(data) else {
            return;
        };
        let resource = |kind: &[u8], name: &[u8]| -> Option<&Object> {
            let group = doc.dereference(resources?.get(kind).ok()?).ok()?.1.as_dict().ok()?;
            Some(doc.dereference(group.get(name).ok()?).ok()?.1)
        };

        let mut ctm = base;
        let mut stack = Vec::new();
        let mut code_len = 1;
        for op in &content.operations {
            let name = || op.operands.first().and_then(|o| o.as_name().ok());
            match op.operator.as_str() {
                "q" => stack.push(ctm),
                "Q" => ctm = stack.pop().unwrap_or(ctm),
                "cm" => {
                    let n: Vec<f64> = op.operands.iter().filter_map(|o| number(doc, o)).collect();
                    if let Ok(m) = Matrix::try_from(n) {
                        ctm = multiply(m, ctm);
                    }
                }
                "BMC" => self.has_layer |= name() == Some(MARKER.as_bytes()),
                "Tf" => {
                    let font = name().and_then(|n| resource(b"Font", n)?.as_dict().ok());
                    let composite = font
                        .and_then(|f| f.get(b"Subtype").and_then(Object::as_name).ok())
                        .is_some_and(|s| s == b"Type0");
                    code_len = if composite { 2 } else { 1 };
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    for operand in &op.operands {
                        self.count(operand, code_len);
                    }
                }
                "BI" => self.image_area += (ctm[0] * ctm[3] - ctm[1] * ctm[2]).abs(),
                "Do" => {
                    let Some(Object::Stream(object)) = name().and_then(|n| resource(b"XObject", n)) else {
                        continue;
                    };
                    match object.dict.get(b"Subtype").and_then(Object::as_name) {
                        Ok(b"Image") => self.image_area += (ctm[0] * ctm[3] - ctm[1] * ctm[2]).abs(),
                        Ok(b"Form") if depth < 8 => {
                            let matrix = object
                                .dict
                                .get(b"Matrix")
                                .and_then(Object::as_array)
                                .ok()
                                .and_then(|m| {
                                    let n: Vec<f64> = m.iter().filter_map(|o| number(doc, o)).collect();
                                    Matrix::try_from(n).ok()
                                })
                                .unwrap_or(IDENTITY);
                            let own = object
                                .dict
                                .get(b"Resources")
                                .ok()
                                .and_then(|r| doc.dereference(r).ok()?.1.as_dict().ok());
                            let data = object.decompressed_content().unwrap_or_default();
                            self.run(doc, &data, own.or(resources), multiply(matrix, ctm), depth + 1);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }

    fn count(&mut self, operand: &Object, code_len: usize) {
        match operand {
            Object::String(bytes, _) => {
                // 0x20 is a space almost everywhere; code 3 is what word
                // processors embed it as in composite fonts.
                self.chars += bytes
                    .chunks(code_len)
                    .filter(|code| !matches!(code, [0x20] | [0, 0x20] | [0, 3]))
                    .count();
            }
            Object::Array(items) => items.iter().for_each(|item| self.count(item, code_len)),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Writing the layer
// ---------------------------------------------------------------------------

/// Gives a page the text layer for `page`, replacing an earlier one.
pub fn apply(doc: &mut Document, page_id: ObjectId, page: &RecognisedPage) -> Result<(), PdfError> {
    let mut contents = contents_without_layer(doc, page_id);
    if page.word_count() > 0 {
        let font_id = glyphless::ensure(doc);
        add_font_resource(doc, page_id, font_id)?;
        let data = layer_content(PageFrame::of(doc, page_id), page);
        let layer = glyphless::add_deflated(doc, dictionary! { MARKER => true }, data.into_bytes());
        // Placed first, the layer starts from a clean graphics state whatever
        // the page's own content does, and that content stays untouched.
        contents.insert(0, layer);
    }
    let contents: Vec<Object> = contents.into_iter().map(Object::Reference).collect();
    doc.get_dictionary_mut(page_id)?.set("Contents", contents);
    Ok(())
}

/// Drops layer streams no page refers to any more.
pub fn remove_unused_layers(doc: &mut Document) {
    let used: std::collections::HashSet<ObjectId> =
        doc.page_iter().flat_map(|page| doc.get_page_contents(page)).collect();
    let unused: Vec<ObjectId> = doc
        .objects
        .keys()
        .filter(|id| !used.contains(id) && is_layer_stream(doc, **id))
        .copied()
        .collect();
    for id in unused {
        doc.objects.remove(&id);
    }
}

/// The page's content streams minus any layer of ours. Streams may be shared
/// between pages, so nothing is edited in place.
fn contents_without_layer(doc: &mut Document, page_id: ObjectId) -> Vec<ObjectId> {
    let mut kept = Vec::new();
    for id in doc.get_page_contents(page_id) {
        if is_layer_stream(doc, id) {
            continue;
        }
        let merged = doc
            .get_object(id)
            .and_then(Object::as_stream)
            .and_then(Stream::decompressed_content)
            .ok()
            .and_then(|data| cut_merged_layer(&data));
        kept.push(match merged {
            Some(rest) => glyphless::add_deflated(doc, Dictionary::new(), rest),
            None => id,
        });
    }
    kept
}

/// Cuts our marked content out of a stream another tool merged it into.
fn cut_merged_layer(data: &[u8]) -> Option<Vec<u8>> {
    let find = |needle: &[u8], from: usize| {
        data[from..].windows(needle.len()).position(|w| w == needle).map(|at| from + at)
    };
    let start = find(format!("/{MARKER} BMC").as_bytes(), 0)?;
    let end = find(b"EMC", start)? + 3;
    Some([&data[..start], &data[end..]].concat())
}

fn add_font_resource(doc: &mut Document, page_id: ObjectId, font_id: ObjectId) -> Result<(), PdfError> {
    materialize_inherited(doc, page_id)?;

    // Resources and its Font entry may each be inline or indirect.
    let resources_id = match doc.get_dictionary(page_id)?.get(b"Resources") {
        Ok(Object::Reference(id)) if doc.get_dictionary(*id).is_ok() => Some(*id),
        Ok(Object::Dictionary(_)) => None,
        _ => {
            doc.get_dictionary_mut(page_id)?.set("Resources", Dictionary::new());
            None
        }
    };
    let fonts_id = {
        let resources = match resources_id {
            Some(id) => doc.get_dictionary(id)?,
            None => doc.get_dictionary(page_id)?.get(b"Resources")?.as_dict()?,
        };
        match resources.get(b"Font") {
            Ok(Object::Reference(id)) if doc.get_dictionary(*id).is_ok() => Some(*id),
            _ => None,
        }
    };

    let fonts = if let Some(id) = fonts_id {
        doc.get_dictionary_mut(id)?
    } else {
        let resources = match resources_id {
            Some(id) => doc.get_dictionary_mut(id)?,
            None => doc.get_dictionary_mut(page_id)?.get_mut(b"Resources")?.as_dict_mut()?,
        };
        if !matches!(resources.get(b"Font"), Ok(Object::Dictionary(_))) {
            resources.set("Font", Dictionary::new());
        }
        resources.get_mut(b"Font")?.as_dict_mut()?
    };
    fonts.set(FONT_RESOURCE, font_id);
    Ok(())
}

/// One text object per line. Every word gets its own origin and is stretched
/// to the width it has on the page; the space after it fills the gap up to the
/// next word, so that a selection runs through the line without holes.
fn layer_content(frame: PageFrame, page: &RecognisedPage) -> String {
    let (shown_width, shown_height) = frame.shown_size();
    let (scale_x, scale_y) = (shown_width / page.width, shown_height / page.height);

    let mut out = format!("q\n/{MARKER} BMC\n");
    for line in &page.lines {
        let size = (line.font_size * scale_y).max(0.5);
        // The raster slope is clockwise, user space counts the other way.
        let (sin, cos) = (frame.text_angle() - line.angle).sin_cos();
        out.push_str(&format!("BT\n3 Tr\n/{FONT_RESOURCE} {size:.2} Tf\n"));
        for (i, word) in line.words.iter().enumerate() {
            let (x, y) = frame.to_user(word.x * scale_x, word.y * scale_y);
            out.push_str(&format!("{cos:.5} {sin:.5} {:.5} {cos:.5} {x:.2} {y:.2} Tm\n", -sin));
            show(&mut out, &word.text, word.width * scale_x, size);

            let Some(next) = line.words.get(i + 1) else { continue };
            if needs_space(&word.text, &next.text) {
                let distance = ((next.x - word.x) * scale_x).hypot((next.y - word.y) * scale_y);
                let gap = if next.x > word.x { distance - word.width * scale_x } else { 0.0 };
                show(&mut out, " ", gap.max(size * 0.05), size);
            }
        }
        out.push_str("ET\n");
    }
    out.push_str("EMC\nQ\n");
    out
}

/// Shows `text` stretched to `width` points.
fn show(out: &mut String, text: &str, width: f64, size: f64) {
    let codes: String = text.encode_utf16().map(|unit| format!("{unit:04X}")).collect();
    let natural = (codes.len() / 4) as f64 * size * glyphless::ADVANCE as f64 / 1000.0;
    let stretch = (width / natural * 100.0).max(1.0);
    out.push_str(&format!("{stretch:.2} Tz <{codes}> Tj\n"));
}
