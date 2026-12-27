//! Physical redaction: removes every trace of selected pages from a document
//! before their flattened picture is put in place.
//!
//! Replacing `/Contents` is not enough. The page's old resources (scans, Form
//! XObjects), form field values, tags and bookmarks all stay reachable from
//! elsewhere in the file. This module works out which objects belong to the
//! redacted pages, which of those another page really draws, and deletes the
//! rest from the object table.

use crate::error::PdfError;
use crate::pdfutil::{
    decoded_content, number, page_box, page_content_refs, page_resources, prune_unreachable,
    scan_content, DictLoc, INHERITABLE_KEYS, NAMED_RESOURCES,
};
use lopdf::{Dictionary, Document, Object, ObjectId};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Objects that were deleted because they carried redacted data.
pub struct PurgeReceipt {
    deleted: HashSet<ObjectId>,
}

impl PurgeReceipt {
    /// Last check before saving: drops whatever became unreachable and fails
    /// instead of writing a file that still holds a deleted object.
    pub fn finish(&self, doc: &mut Document) -> Result<(), PdfError> {
        prune_unreachable(doc);
        if self.deleted.iter().any(|id| doc.objects.contains_key(id)) {
            return Err(PdfError::Custom(
                "Sansürlenen içerik dosyadan tamamen silinemedi; dosya kaydedilmedi.".into(),
            ));
        }
        Ok(())
    }
}

/// Turns `pages` (page number → object id) into blank pages of the same size
/// and deletes all data that belonged to them. Other pages keep working.
pub fn purge_pages(
    doc: &mut Document,
    pages: &BTreeMap<u32, ObjectId>,
) -> Result<PurgeReceipt, PdfError> {
    let redacted: HashSet<ObjectId> = pages.values().copied().collect();
    let survivors: Vec<ObjectId> = doc
        .page_iter()
        .filter(|id| !redacted.contains(id))
        .collect();

    // 1. Survey the untouched document.
    let drawn = RenderWalk::run(doc, redacted.iter().copied(), None);
    let kept = {
        let mut walk = RenderWalk::new(doc, Some(&drawn.reached));
        survivors.iter().for_each(|id| walk.visit_page(*id));
        walk.visit_document_parts();
        walk.finish()
    };
    let mut private = PrivateWalk::new(doc);
    redacted.iter().for_each(|id| private.visit_page(*id));
    let mut deleted = private.found;
    let structure = structure_objects(doc);

    // 2. Rewrite everything that refers to the redacted pages.
    neutralize_outline(doc, pages);
    deleted.extend(strip_form_fields(doc, &redacted, &survivors));
    deleted.retain(|id| !kept.reached.contains(id) && !redacted.contains(id));
    // Tags of the whole document go, even if a link still points at them.
    deleted.extend(structure);
    strip_document_metadata(doc);
    filter_shared_resources(doc, &drawn, &kept, &deleted);
    for id in &redacted {
        reset_page(doc, *id)?;
    }

    // 3. Delete by object id, whatever path would still lead there.
    delete_objects(doc, &deleted);
    prune_unreachable(doc);
    Ok(PurgeReceipt { deleted })
}

/// Removes entries whose name starts with one of `prefixes` from the resources
/// of `pages` when nothing uses them any more (stripped overlays, removed
/// watermarks). Dictionaries shared with other pages are checked against those.
pub fn drop_unused_entries(doc: &mut Document, pages: &[ObjectId], prefixes: &[&str]) {
    let locations = |doc: &Document, page_id: ObjectId| -> Vec<DictLoc> {
        page_resources(doc, page_id)
            .map(|res| {
                NAMED_RESOURCES
                    .iter()
                    .filter_map(|key| res.child(doc, key))
                    .collect()
            })
            .unwrap_or_default()
    };
    let affected: HashSet<DictLoc> = pages.iter().flat_map(|id| locations(doc, *id)).collect();
    let related: Vec<ObjectId> = doc
        .page_iter()
        .filter(|id| locations(doc, *id).iter().any(|loc| affected.contains(loc)))
        .collect();
    let usage = RenderWalk::run(doc, related.into_iter(), None).usage;

    for loc in affected {
        let Some(used) = usage.get(&loc).filter(|used| !used.opaque) else {
            continue;
        };
        if let Some(entries) = loc.get_mut(doc) {
            entries.as_hashmap_mut().retain(|name, _| {
                let ours = prefixes
                    .iter()
                    .any(|prefix| name.starts_with(prefix.as_bytes()));
                !ours || used.names.contains(name)
            });
        }
    }
}

/// Resource names used through one category dictionary (e.g. one `/XObject`).
#[derive(Debug, Default)]
struct NameUse {
    names: HashSet<Vec<u8>>,
    /// Some content using this dictionary could not be decoded.
    opaque: bool,
}

/// Outcome of [`RenderWalk`].
struct RenderedObjects {
    /// Every object needed to draw the visited pages.
    reached: HashSet<ObjectId>,
    /// Names used per category dictionary; also lists unused dictionaries.
    usage: HashMap<DictLoc, NameUse>,
}

/// Follows what a viewer would actually draw: resources count only when a
/// content stream names them, not merely because a dictionary lists them.
struct RenderWalk<'a> {
    doc: &'a Document,
    /// Objects never credited to content that cannot be decoded.
    excluded: Option<&'a HashSet<ObjectId>>,
    out: RenderedObjects,
    contents_seen: HashSet<(ObjectId, Option<DictLoc>)>,
    pending: Vec<(ObjectId, Option<DictLoc>)>,
}

impl<'a> RenderWalk<'a> {
    fn new(doc: &'a Document, excluded: Option<&'a HashSet<ObjectId>>) -> Self {
        Self {
            doc,
            excluded,
            out: RenderedObjects {
                reached: HashSet::new(),
                usage: HashMap::new(),
            },
            contents_seen: HashSet::new(),
            pending: Vec::new(),
        }
    }

    fn run(
        doc: &'a Document,
        pages: impl Iterator<Item = ObjectId>,
        excluded: Option<&'a HashSet<ObjectId>>,
    ) -> RenderedObjects {
        let mut walk = Self::new(doc, excluded);
        pages.for_each(|id| walk.visit_page(id));
        walk.finish()
    }

    fn finish(self) -> RenderedObjects {
        self.out
    }

    fn visit_page(&mut self, page_id: ObjectId) {
        let doc = self.doc;
        let Ok(page) = doc.get_dictionary(page_id) else {
            return;
        };
        let resources = page_resources(doc, page_id);
        self.out.reached.insert(page_id);

        // Operands may be split between streams, so they are scanned as one.
        let mut content = Some(Vec::new());
        for id in page_content_refs(doc, page_id) {
            self.out.reached.insert(id);
            let decoded = doc
                .get_object(id)
                .and_then(Object::as_stream)
                .ok()
                .and_then(decoded_content);
            content = content.zip(decoded).map(|(mut all, part)| {
                all.extend(part);
                all.push(b'\n');
                all
            });
        }
        // An indirect `/Contents` array is an object of its own.
        self.out
            .reached
            .extend(page.get(b"Contents").and_then(Object::as_reference));
        self.visit_content(content.as_deref(), resources.as_ref());

        for (key, value) in page.iter() {
            if !INHERITABLE_KEYS.contains(&key.as_slice()) && key != b"Contents" && key != b"B" {
                self.queue(value, resources.as_ref());
            }
        }
        self.drain();
    }

    /// Parts of the catalog that must survive no matter which page used them:
    /// document attachments, form default resources, and layers.
    fn visit_document_parts(&mut self) {
        let doc = self.doc;
        let Ok(catalog) = doc.catalog() else { return };
        for key in [b"Names".as_slice(), b"OCProperties"] {
            if let Ok(value) = catalog.get(key) {
                self.queue(value, None);
            }
        }
        let defaults = doc
            .trailer
            .get(b"Root")
            .and_then(Object::as_reference)
            .ok()
            .and_then(|root| DictLoc::object(root).child(doc, b"AcroForm"))
            .and_then(|form| form.child(doc, b"DR"));
        if let Some(defaults) = defaults {
            // Appearances built later may pick any of these by name.
            for key in NAMED_RESOURCES {
                if let Some(loc) = defaults.child(doc, key) {
                    self.out.usage.entry(loc).or_default().opaque = true;
                }
            }
            self.out.reached.insert(defaults.id);
            if let Some(dict) = defaults.get(doc) {
                self.queue_dict(dict, None);
            }
        }
        self.drain();
    }

    fn drain(&mut self) {
        while let Some((id, resources)) = self.pending.pop() {
            self.visit_object(id, resources);
        }
    }

    /// Queues every reference inside a direct value.
    fn queue(&mut self, value: &Object, resources: Option<&DictLoc>) {
        match value {
            Object::Reference(id) => self.pending.push((*id, resources.cloned())),
            Object::Array(items) => items.iter().for_each(|v| self.queue(v, resources)),
            Object::Dictionary(dict) => self.queue_dict(dict, resources),
            _ => {}
        }
    }

    fn queue_dict(&mut self, dict: &Dictionary, resources: Option<&DictLoc>) {
        for (key, value) in dict.iter() {
            // Links back to pages, parents, or other annotations are not
            // something this object needs in order to be drawn. Resources are
            // followed by name in `visit_content`.
            let is_link = matches!(
                key.as_slice(),
                b"Resources"
                    | b"Parent"
                    | b"P"
                    | b"Popup"
                    | b"IRT"
                    | b"Kids"
                    | b"Fields"
                    | b"T"
                    | b"Dest"
            );
            // Name trees and field-less dictionaries do need their kids.
            let is_tree_kids = key == b"Kids" && !dict.has(b"T") && !dict.has(b"Subtype");
            if !is_link || is_tree_kids {
                self.queue(value, resources);
            }
        }
    }

    fn visit_object(&mut self, id: ObjectId, inherited: Option<DictLoc>) {
        let doc = self.doc;
        let Ok(object) = doc.get_object(id) else {
            return;
        };
        if is_document_node(object) {
            return;
        }
        let first_visit = self.out.reached.insert(id);
        match object {
            Object::Stream(stream) => {
                if is_drawing(&stream.dict) {
                    let resources = DictLoc::object(id).child(doc, b"Resources").or(inherited);
                    if self.contents_seen.insert((id, resources.clone())) {
                        let content = decoded_content(stream);
                        self.visit_content(content.as_deref(), resources.as_ref());
                    }
                    if first_visit {
                        self.queue_dict(&stream.dict, resources.as_ref());
                    }
                } else if first_visit {
                    self.queue_dict(&stream.dict, None);
                }
            }
            Object::Dictionary(dict) if is_type3_font(dict) => {
                let resources = DictLoc::object(id).child(doc, b"Resources").or(inherited);
                for glyph in type3_glyphs(doc, dict) {
                    self.out.reached.insert(glyph);
                    if self.contents_seen.insert((glyph, resources.clone())) {
                        let content = doc
                            .get_object(glyph)
                            .and_then(Object::as_stream)
                            .ok()
                            .and_then(decoded_content);
                        self.visit_content(content.as_deref(), resources.as_ref());
                    }
                }
                if first_visit {
                    self.queue_dict(dict, resources.as_ref());
                }
            }
            other if first_visit => match other {
                Object::Dictionary(dict) => self.queue_dict(dict, inherited.as_ref()),
                value => self.queue(value, inherited.as_ref()),
            },
            _ => {}
        }
    }

    /// Credits the resources named by one piece of content (`None` when it
    /// could not be decoded).
    fn visit_content(&mut self, content: Option<&[u8]>, resources: Option<&DictLoc>) {
        let doc = self.doc;
        let Some(resources) = resources else { return };
        let Some(dict) = resources.get(doc) else {
            return;
        };
        self.out.reached.insert(resources.id);
        let scan = content.map(scan_content);

        for (index, key) in NAMED_RESOURCES.iter().enumerate() {
            let Some(loc) = resources.child(doc, key) else {
                continue;
            };
            let Some(entries) = loc.get(doc) else {
                continue;
            };
            self.out.reached.insert(loc.id);
            let used: Vec<&Object> = match &scan {
                Some(scan) => scan.names[index]
                    .iter()
                    .filter_map(|n| entries.get(n).ok())
                    .collect(),
                // Unknown usage: assume everything except what a redacted
                // page is known to draw.
                None => entries
                    .iter()
                    .map(|(_, value)| value)
                    .filter(|value| !self.is_excluded(value))
                    .collect(),
            };
            let usage = self.out.usage.entry(loc).or_default();
            match &scan {
                Some(scan) => usage.names.extend(scan.names[index].iter().cloned()),
                None => usage.opaque = true,
            }
            for value in used {
                self.queue(value, Some(resources));
            }
        }
        for (key, value) in dict.iter() {
            if !NAMED_RESOURCES.contains(&key.as_slice()) {
                self.queue(value, Some(resources));
            }
        }
    }

    fn is_excluded(&self, value: &Object) -> bool {
        match (self.excluded, value) {
            (Some(excluded), Object::Reference(id)) => excluded.contains(id),
            _ => false,
        }
    }
}

/// Collects everything that hangs off a redacted page, used or not: contents,
/// resources, annotations with their appearances, thumbnail, private data.
struct PrivateWalk<'a> {
    doc: &'a Document,
    found: HashSet<ObjectId>,
}

impl<'a> PrivateWalk<'a> {
    fn new(doc: &'a Document) -> Self {
        Self {
            doc,
            found: HashSet::new(),
        }
    }

    fn visit_page(&mut self, page_id: ObjectId) {
        let doc = self.doc;
        let Ok(page) = doc.get_dictionary(page_id) else {
            return;
        };
        self.visit_dict(page);
        // Possibly inherited from an ancestor node.
        if let Some(resources) = page_resources(doc, page_id) {
            if resources == DictLoc::object(resources.id) {
                self.drain(vec![resources.id]);
            } else if let Some(dict) = resources.get(doc) {
                self.visit_dict(dict);
            }
        }
    }

    fn visit_dict(&mut self, dict: &Dictionary) {
        let mut pending = Vec::new();
        Self::expand_dict(dict, &mut pending);
        self.drain(pending);
    }

    fn drain(&mut self, mut pending: Vec<ObjectId>) {
        while let Some(id) = pending.pop() {
            let Ok(object) = self.doc.get_object(id) else {
                continue;
            };
            let plain_font = object
                .as_dict()
                .is_ok_and(|d| d.has_type(b"Font") && !is_type3_font(d));
            if !is_document_node(object) && !plain_font && self.found.insert(id) {
                Self::expand(object, &mut pending);
            }
        }
    }

    fn expand(value: &Object, pending: &mut Vec<ObjectId>) {
        match value {
            Object::Reference(id) => pending.push(*id),
            Object::Array(items) => items.iter().for_each(|v| Self::expand(v, pending)),
            Object::Dictionary(dict) => Self::expand_dict(dict, pending),
            Object::Stream(stream) => Self::expand_dict(&stream.dict, pending),
            _ => {}
        }
    }

    fn expand_dict(dict: &Dictionary, pending: &mut Vec<ObjectId>) {
        for (key, value) in dict.iter() {
            // Links to other pages and fields, or things routinely shared with
            // parts of the document that do not go through a page.
            let shared = matches!(
                key.as_slice(),
                b"Parent"
                    | b"P"
                    | b"Kids"
                    | b"A"
                    | b"AA"
                    | b"Dest"
                    | b"OC"
                    | b"ColorSpace"
                    | b"CS"
                    | b"B"
            );
            if !shared {
                Self::expand(value, pending);
            }
        }
    }
}

/// Page tree nodes, the catalog, and layer definitions belong to the document.
fn is_document_node(object: &Object) -> bool {
    let kind = object
        .as_dict()
        .and_then(|d| d.get(b"Type"))
        .and_then(Object::as_name);
    matches!(
        kind,
        Ok(b"Page" | b"Pages" | b"Catalog" | b"OCG" | b"OCMD" | b"StructTreeRoot" | b"StructElem")
    )
}

/// Form XObjects, appearance streams and tiling patterns: streams with drawing
/// operators and resources of their own.
fn is_drawing(dict: &Dictionary) -> bool {
    let is_form = dict
        .get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|name| name == b"Form");
    let is_tiling = dict
        .get(b"PatternType")
        .and_then(Object::as_i64)
        .is_ok_and(|kind| kind == 1);
    is_form || is_tiling || (dict.has(b"BBox") && !dict.has(b"ShadingType"))
}

fn is_type3_font(dict: &Dictionary) -> bool {
    dict.get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|name| name == b"Type3")
}

fn type3_glyphs(doc: &Document, font: &Dictionary) -> Vec<ObjectId> {
    font.get(b"CharProcs")
        .and_then(|v| doc.dereference(v))
        .and_then(|(_, v)| v.as_dict())
        .map(|glyphs| {
            glyphs
                .iter()
                .filter_map(|(_, v)| v.as_reference().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Drops resource entries of redacted pages that no remaining page names.
/// Matters for dictionaries shared between pages or inherited from the page
/// tree, and for inline values (property lists with ActualText, soft masks).
fn filter_shared_resources(
    doc: &mut Document,
    drawn: &RenderedObjects,
    kept: &RenderedObjects,
    deleted: &HashSet<ObjectId>,
) {
    let nobody = NameUse::default();
    for loc in drawn.usage.keys() {
        let used = kept.usage.get(loc).unwrap_or(&nobody);
        if let Some(entries) = loc.get_mut(doc) {
            entries.as_hashmap_mut().retain(|name, value| {
                let secret = matches!(value, Object::Reference(id) if deleted.contains(id));
                used.names.contains(name) || (used.opaque && !secret)
            });
        }
    }
}

/// Rebuilds the page dictionary with nothing but its geometry.
fn reset_page(doc: &mut Document, page_id: ObjectId) -> Result<(), PdfError> {
    let old = doc.get_dictionary(page_id)?;
    let mut page = Dictionary::new();
    page.set("Type", Object::Name(b"Page".to_vec()));
    if let Ok(parent) = old.get(b"Parent") {
        page.set("Parent", parent.clone());
    }
    if let Some(value) = old.get(b"UserUnit").ok().and_then(|v| number(doc, v)) {
        page.set("UserUnit", Object::Real(value as f32));
    }
    let rect = |values: [f64; 4]| {
        Object::Array(
            values
                .iter()
                .map(|v| {
                    if v.fract() == 0.0 {
                        Object::Integer(*v as i64)
                    } else {
                        Object::Real(*v as f32)
                    }
                })
                .collect(),
        )
    };
    let media = page_box(doc, page_id, b"MediaBox").unwrap_or([0.0, 0.0, 612.0, 792.0]);
    page.set("MediaBox", rect(media));
    if let Some(crop) = page_box(doc, page_id, b"CropBox") {
        page.set("CropBox", rect(crop));
    }
    let rotate = crate::pdfutil::inherited_value(doc, page_id, b"Rotate")
        .and_then(|v| number(doc, &v))
        .unwrap_or(0.0) as i64;
    if rotate != 0 {
        page.set("Rotate", Object::Integer(rotate));
    }
    page.set("Resources", Dictionary::new());
    doc.set_object(page_id, page);
    Ok(())
}

/// Removes the widgets of redacted pages from the form tree. Fields left
/// without widgets go with their value; fields that also appear on another
/// page stay. Returns the deleted objects including their values.
fn strip_form_fields(
    doc: &mut Document,
    redacted: &HashSet<ObjectId>,
    survivors: &[ObjectId],
) -> HashSet<ObjectId> {
    let Some(form) = doc
        .trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .ok()
        .and_then(|root| DictLoc::object(root).child(doc, b"AcroForm"))
    else {
        return HashSet::new();
    };
    let annotations = |doc: &Document, page_id: ObjectId| -> Vec<ObjectId> {
        doc.get_dictionary(page_id)
            .and_then(|d| d.get(b"Annots"))
            .and_then(|v| doc.dereference(v))
            .and_then(|(_, v)| v.as_array())
            .map(|items| items.iter().filter_map(|v| v.as_reference().ok()).collect())
            .unwrap_or_default()
    };
    let mut pruner = FieldPruner {
        redacted,
        on_redacted: redacted
            .iter()
            .flat_map(|id| annotations(doc, *id))
            .collect(),
        on_survivor: survivors
            .iter()
            .flat_map(|id| annotations(doc, *id))
            .collect(),
        visited: HashSet::new(),
        removed: Vec::new(),
    };

    let array = |doc: &Document, key: &[u8]| -> Option<Vec<Object>> {
        let value = form.get(doc)?.get(key).ok()?;
        doc.dereference(value).ok()?.1.as_array().ok().cloned()
    };
    let fields = array(doc, b"Fields").unwrap_or_default();
    let fields: Vec<Object> = fields
        .into_iter()
        .filter_map(|f| pruner.keep(doc, f))
        .collect();

    // Values may live in their own objects (rich text streams, signatures).
    let mut values = PrivateWalk::new(doc);
    for id in &pruner.removed {
        values.found.insert(*id);
        if let Ok(dict) = doc.get_dictionary(*id) {
            values.visit_dict(dict);
        }
    }
    let removed = values.found;

    if let Some(form) = form.get_mut(doc) {
        form.set("Fields", Object::Array(fields));
        // XFA repeats every value of the whole form as XML.
        form.remove(b"XFA");
    }
    removed
}

struct FieldPruner<'a> {
    redacted: &'a HashSet<ObjectId>,
    on_redacted: HashSet<ObjectId>,
    on_survivor: HashSet<ObjectId>,
    visited: HashSet<ObjectId>,
    removed: Vec<ObjectId>,
}

impl FieldPruner<'_> {
    /// Returns the field (with filtered kids) if any part of it survives.
    fn keep(&mut self, doc: &mut Document, field: Object) -> Option<Object> {
        let id = field.as_reference().ok();
        if id.is_some_and(|id| !self.visited.insert(id)) {
            return Some(field);
        }
        let Some(dict) = doc
            .dereference(&field)
            .ok()
            .and_then(|(_, v)| v.as_dict().ok())
        else {
            return Some(field);
        };
        let kids: Vec<Object> = dict
            .get(b"Kids")
            .and_then(|v| doc.dereference(v))
            .and_then(|(_, v)| v.as_array())
            .cloned()
            .unwrap_or_default();

        if kids.is_empty() {
            let page = dict.get(b"P").and_then(Object::as_reference);
            let listed = |set: &HashSet<ObjectId>| id.is_some_and(|id| set.contains(&id));
            let gone = !listed(&self.on_survivor)
                && (listed(&self.on_redacted) || page.is_ok_and(|p| self.redacted.contains(&p)));
            if gone {
                self.removed.extend(id);
                return None;
            }
            return Some(field);
        }

        let kept: Vec<Object> = kids
            .into_iter()
            .filter_map(|kid| self.keep(doc, kid))
            .collect();
        if kept.is_empty() {
            self.removed.extend(id);
            return None;
        }
        match field {
            Object::Dictionary(mut dict) => {
                dict.set("Kids", Object::Array(kept));
                Some(Object::Dictionary(dict))
            }
            _ => {
                let (Some(target), _) = doc.dereference(&field).ok()? else {
                    return Some(field);
                };
                if let Ok(dict) = doc.get_dictionary_mut(target) {
                    dict.set("Kids", Object::Array(kept));
                }
                Some(field)
            }
        }
    }
}

/// Document-wide data that repeats page text or describes the original file.
fn strip_document_metadata(doc: &mut Document) {
    doc.trailer.remove(b"Info");
    if let Ok(catalog) = doc.catalog_mut() {
        for key in [
            b"Metadata".as_slice(),
            b"PieceInfo",
            b"StructTreeRoot",
            b"MarkInfo",
            b"SpiderInfo",
        ] {
            catalog.remove(key);
        }
    }
}

/// All nodes of the tag tree. They hold ActualText/Alt copies of page text and
/// can also be reached from bookmarks (`/SE`), so they are deleted by id.
fn structure_objects(doc: &Document) -> HashSet<ObjectId> {
    let mut found = HashSet::new();
    let Ok(root) = doc.catalog().and_then(|c| c.get(b"StructTreeRoot")) else {
        return found;
    };
    fn collect(value: &Object, out: &mut Vec<ObjectId>) {
        match value {
            Object::Reference(id) => out.push(*id),
            Object::Array(items) => items.iter().for_each(|v| collect(v, out)),
            Object::Dictionary(dict) => dict
                .iter()
                // Page content, annotations and attachments are only pointed at.
                .filter(|(key, _)| !matches!(key.as_slice(), b"Pg" | b"Obj" | b"Stm" | b"AF"))
                .for_each(|(_, v)| collect(v, out)),
            _ => {}
        }
    }
    let mut pending = Vec::new();
    collect(root, &mut pending);
    while let Some(id) = pending.pop() {
        let Ok(object) = doc.get_object(id) else {
            continue;
        };
        let page_node = object
            .as_dict()
            .and_then(|d| d.get(b"Type"))
            .and_then(Object::as_name)
            .is_ok_and(|name| matches!(name, b"Page" | b"Pages" | b"Catalog"));
        if !page_node && found.insert(id) {
            collect(object, &mut pending);
        }
    }
    found
}

/// Bookmarks usually repeat the heading they point at: items leading to a
/// redacted page get a neutral title.
fn neutralize_outline(doc: &mut Document, pages: &BTreeMap<u32, ObjectId>) {
    let destinations = Destinations::collect(doc);
    let mut titles: Vec<(ObjectId, u32)> = Vec::new();
    let mut seen = HashSet::new();
    let mut pending: Vec<ObjectId> = doc
        .catalog()
        .and_then(|c| c.get(b"Outlines"))
        .and_then(Object::as_reference)
        .into_iter()
        .collect();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Ok(item) = doc.get_dictionary(id) else {
            continue;
        };
        for key in [b"First".as_slice(), b"Next"] {
            pending.extend(item.get(key).and_then(Object::as_reference));
        }
        let target = destinations.of_outline_item(doc, item);
        if let Some((number, _)) = pages.iter().find(|(_, page)| Some(**page) == target) {
            titles.push((id, *number));
        }
    }
    for (id, number) in titles {
        if let Ok(item) = doc.get_dictionary_mut(id) {
            item.set("Title", Object::string_literal(format!("Sayfa {number}")));
        }
    }
}

/// Lookup table for named destinations and page indices.
struct Destinations {
    pages: Vec<ObjectId>,
    named: HashMap<Vec<u8>, Object>,
}

impl Destinations {
    fn collect(doc: &Document) -> Self {
        let mut named = HashMap::new();
        if let Ok(catalog) = doc.catalog() {
            let resolve = |value: &Object| doc.dereference(value).ok().map(|(_, v)| v.clone());
            // PDF 1.1 style dictionary
            if let Some(Object::Dictionary(dests)) = catalog.get(b"Dests").ok().and_then(resolve) {
                named.extend(
                    dests
                        .iter()
                        .map(|(name, value)| (name.clone(), value.clone())),
                );
            }
            // Name tree
            let tree = catalog.get(b"Names").ok().and_then(resolve);
            let root = tree
                .as_ref()
                .and_then(|t| t.as_dict().ok())
                .and_then(|t| t.get(b"Dests").ok());
            let mut pending: Vec<Object> = root.cloned().into_iter().collect();
            let mut seen = HashSet::new();
            while let Some(node) = pending.pop() {
                if node.as_reference().is_ok_and(|id| !seen.insert(id)) {
                    continue;
                }
                let Some(Object::Dictionary(node)) = resolve(&node) else {
                    continue;
                };
                if let Some(Object::Array(kids)) = node.get(b"Kids").ok().and_then(resolve) {
                    pending.extend(kids);
                }
                if let Some(Object::Array(entries)) = node.get(b"Names").ok().and_then(resolve) {
                    for pair in entries.chunks_exact(2) {
                        if let Some(Object::String(name, _)) = resolve(&pair[0]) {
                            named.insert(name, pair[1].clone());
                        }
                    }
                }
            }
        }
        Self {
            pages: doc.page_iter().collect(),
            named,
        }
    }

    /// Page an outline item leads to.
    fn of_outline_item(&self, doc: &Document, item: &Dictionary) -> Option<ObjectId> {
        if let Ok(dest) = item.get(b"Dest") {
            return self.page_of(doc, dest, 0);
        }
        let entry = |key: &[u8]| {
            let (_, value) = doc.dereference(item.get(key).ok()?).ok()?;
            value.as_dict().ok()
        };
        if let Some(action) = entry(b"A") {
            let kind = action.get(b"S").and_then(Object::as_name);
            return match kind {
                Ok(b"GoTo") => self.page_of(doc, action.get(b"D").ok()?, 0),
                _ => None,
            };
        }
        // Only a structure element is given; it names the page of its content.
        entry(b"SE")?.get(b"Pg").ok()?.as_reference().ok()
    }

    fn page_of(&self, doc: &Document, dest: &Object, depth: usize) -> Option<ObjectId> {
        if depth > 8 {
            return None;
        }
        match doc.dereference(dest).ok()?.1 {
            Object::Array(items) => match items.first()? {
                Object::Reference(id) => Some(*id),
                Object::Integer(index) => self.pages.get(usize::try_from(*index).ok()?).copied(),
                _ => None,
            },
            Object::Dictionary(dict) => self.page_of(doc, dict.get(b"D").ok()?, depth + 1),
            Object::Name(name) | Object::String(name, _) => {
                self.page_of(doc, self.named.get(name)?, depth + 1)
            }
            _ => None,
        }
    }
}

/// Deletes objects together with every reference to them.
fn delete_objects(doc: &mut Document, ids: &HashSet<ObjectId>) {
    fn is_gone(value: &Object, ids: &HashSet<ObjectId>) -> bool {
        matches!(value, Object::Reference(id) if ids.contains(id))
    }
    fn clean_dict(dict: &mut Dictionary, ids: &HashSet<ObjectId>) {
        dict.as_hashmap_mut()
            .retain(|_, value| !is_gone(value, ids));
        dict.iter_mut().for_each(|(_, value)| clean(value, ids));
    }
    fn clean(value: &mut Object, ids: &HashSet<ObjectId>) {
        match value {
            Object::Array(items) => {
                items.retain(|item| !is_gone(item, ids));
                items.iter_mut().for_each(|item| clean(item, ids));
            }
            Object::Dictionary(dict) => clean_dict(dict, ids),
            Object::Stream(stream) => clean_dict(&mut stream.dict, ids),
            _ => {}
        }
    }
    doc.objects.retain(|id, _| !ids.contains(id));
    clean_dict(&mut doc.trailer, ids);
    doc.objects
        .values_mut()
        .for_each(|object| clean(object, ids));
}
