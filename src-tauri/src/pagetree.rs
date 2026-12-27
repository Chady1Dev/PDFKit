//! Taking pages out of a document and joining documents.
//!
//! Moving the pages themselves is the easy part. Bookmarks, form fields, tags
//! and shared resources refer to pages from elsewhere in the file: followed
//! blindly they keep deleted pages inside the output, ignored they are lost.

use crate::commands::redaction::drop_unused_entries;
use crate::error::PdfError;
use crate::pdfutil::{
    collect_references, decoded_content, inherited_value, number, page_content_refs, page_resources,
    prune_unreachable, DictLoc, INHERITABLE_KEYS, NAMED_RESOURCES,
};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Guard against cyclic trees in damaged files.
const MAX_DEPTH: usize = 64;

/// A page of the output: the page of the source and an extra clockwise turn.
pub type Pick = (ObjectId, i64);

/// Builds a document that holds only `picks`, in that order.
///
/// Nothing that belonged to the other pages is copied: their contents, the
/// bookmarks that lead to them, their form fields and their images in shared
/// resources. Tags describe the whole document, so they only stay if no page
/// is left out. Call [`resolve_named_destinations`] on the source first.
pub fn extract_pages(source: &Document, picks: &[Pick]) -> Result<Document, PdfError> {
    let all: Vec<ObjectId> = source.page_iter().collect();
    let kept: HashSet<ObjectId> = picks.iter().map(|(id, _)| *id).collect();
    let dropped: HashSet<ObjectId> = all.iter().copied().filter(|id| !kept.contains(id)).collect();
    let same_order = all.iter().eq(picks.iter().map(|(id, _)| id));

    let mut out = Document::with_version(source.version.clone());
    out.max_id = source.max_id;
    let pages_id = out.new_object_id();

    let mut order = Vec::with_capacity(picks.len());
    for &(id, turn) in picks {
        let mut page = standalone_page(source, id)?;
        let rotate = page.get(b"Rotate").ok().and_then(|v| number(source, v)).unwrap_or(0.0) as i64;
        match (rotate + turn).rem_euclid(360) {
            0 => drop(page.remove(b"Rotate")),
            angle => page.set("Rotate", Object::Integer(angle)),
        }
        page.set("Parent", Object::Reference(pages_id));
        if !dropped.is_empty() {
            page.remove(b"StructParents");
        }
        // A page may only occur once in the tree, so a repeated one is copied.
        let target = if out.objects.contains_key(&id) { out.new_object_id() } else { id };
        out.objects.insert(target, Object::Dictionary(page));
        order.push(target);
    }
    out.objects.insert(pages_id, Object::Dictionary(pages_node(&order, order.len())));

    let root_id = source.trailer.get(b"Root")?.as_reference()?;
    let mut catalog = source.catalog()?.clone();
    catalog.set("Pages", Object::Reference(pages_id));
    if !same_order {
        catalog.remove(b"PageLabels");
    }
    if !dropped.is_empty() {
        for key in [b"StructTreeRoot".as_slice(), b"MarkInfo", b"Dests"] {
            catalog.remove(key);
        }
    }
    out.objects.insert(root_id, Object::Dictionary(catalog));
    for key in ["Root", "Info", "ID"] {
        if let Ok(value) = source.trailer.get(key.as_bytes()) {
            out.trailer.set(key, value.clone());
        }
    }
    copy_reachable(source, &mut out, &dropped);

    if !dropped.is_empty() {
        if let Some(names) = catalog_entry(&out, b"Names") {
            if let Some(names) = names.get_mut(&mut out) {
                names.remove(b"Dests");
            }
        }
        prune_outline(&mut out);
        prune_open_action(&mut out);
        prune_form(&mut out, &annotations(source, dropped.iter()), &annotations(source, kept.iter()));
        filter_shared_resources(source, &mut out, &dropped, &order);
    }
    if !same_order || picks.iter().any(|(_, turn)| turn % 360 != 0) {
        renumber_editor_data(source, &mut out, &all, picks);
    }
    prune_unreachable(&mut out);
    Ok(out)
}

fn pages_node(kids: &[ObjectId], count: usize) -> Dictionary {
    Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Pages".to_vec())),
        ("Kids", Object::Array(kids.iter().map(|id| Object::Reference(*id)).collect())),
        ("Count", Object::Integer(count as i64)),
    ])
}

/// The page dictionary with everything it inherits from the page tree.
fn standalone_page(doc: &Document, id: ObjectId) -> Result<Dictionary, PdfError> {
    let mut page = doc.get_dictionary(id)?.clone();
    for key in INHERITABLE_KEYS {
        if !page.has(key) {
            if let Some(value) = inherited_value(doc, id, key) {
                page.set(key, value);
            }
        }
    }
    if !page.has(b"MediaBox") {
        page.set("MediaBox", vec![0.into(), 0.into(), 612.into(), 792.into()]);
    }
    Ok(page)
}

/// Copies what the objects of `out` refer to, except pages and the page tree.
fn copy_reachable(source: &Document, out: &mut Document, dropped: &HashSet<ObjectId>) {
    let mut pending = Vec::new();
    out.trailer.iter().for_each(|(_, value)| collect_references(value, &mut pending));
    out.objects.values().for_each(|object| collect_references(object, &mut pending));
    while let Some(id) = pending.pop() {
        if out.objects.contains_key(&id) || dropped.contains(&id) {
            continue;
        }
        let Some(object) = source.objects.get(&id) else { continue };
        if object.as_dict().is_ok_and(|dict| dict.has_type(b"Pages")) {
            continue;
        }
        collect_references(object, &mut pending);
        out.objects.insert(id, object.clone());
    }
}

/// Address of a dictionary in the catalog, whether it is inline or not.
fn catalog_entry(doc: &Document, key: &[u8]) -> Option<DictLoc> {
    let root = doc.trailer.get(b"Root").and_then(Object::as_reference).ok()?;
    DictLoc::object(root).child(doc, key)
}

fn reference(dict: &Dictionary, key: &[u8]) -> Option<ObjectId> {
    dict.get(key).and_then(Object::as_reference).ok()
}

/// A direct or indirect array; empty if there is none.
fn array(doc: &Document, dict: &Dictionary, key: &[u8]) -> Vec<Object> {
    dict.get(key)
        .and_then(|value| doc.dereference(value))
        .and_then(|(_, value)| value.as_array().cloned())
        .unwrap_or_default()
}

fn annotations<'a>(doc: &Document, pages: impl Iterator<Item = &'a ObjectId>) -> HashSet<ObjectId> {
    pages
        .filter_map(|id| doc.get_dictionary(*id).ok())
        .flat_map(|page| array(doc, page, b"Annots"))
        .filter_map(|annotation| annotation.as_reference().ok())
        .collect()
}

// --- Destinations ----------------------------------------------------------

/// Entries of a name tree in document order.
fn name_tree(doc: &Document, root: &Object) -> Vec<(Vec<u8>, Object)> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut pending = vec![root.clone()];
    while let Some(node) = pending.pop() {
        if node.as_reference().is_ok_and(|id| !seen.insert(id)) {
            continue;
        }
        let Some(node) = doc.dereference(&node).ok().and_then(|(_, v)| v.as_dict().ok()) else {
            continue;
        };
        pending.extend(array(doc, node, b"Kids").into_iter().rev());
        for pair in array(doc, node, b"Names").chunks_exact(2) {
            if let Ok((_, Object::String(name, _))) = doc.dereference(&pair[0]) {
                entries.push((name.clone(), pair[1].clone()));
            }
        }
    }
    entries
}

/// Replaces named destinations by the places they stand for. Links and
/// bookmarks then work without the name tree, whose names may clash when files
/// are joined and which lists every page when a file is split.
pub fn resolve_named_destinations(doc: &mut Document) {
    let mut named: HashMap<Vec<u8>, Object> = HashMap::new();
    if let Some(dests) = catalog_entry(doc, b"Dests").and_then(|loc| loc.get(doc).cloned()) {
        named.extend(dests.iter().map(|(name, value)| (name.clone(), value.clone())));
    }
    if let Some(names) = catalog_entry(doc, b"Names").and_then(|loc| loc.get(doc)) {
        if let Ok(root) = names.get(b"Dests") {
            named.extend(name_tree(doc, root));
        }
    }
    // An entry is `[page …]`, or a dictionary with that array under /D.
    let places: HashMap<Vec<u8>, Object> = named
        .into_iter()
        .filter_map(|(name, value)| {
            let (_, mut place) = doc.dereference(&value).ok()?;
            if let Ok(dict) = place.as_dict() {
                place = doc.dereference(dict.get(b"D").ok()?).ok()?.1;
            }
            place.as_array().ok()?;
            Some((name, place.clone()))
        })
        .collect();
    if places.is_empty() {
        return;
    }

    fn visit(value: &mut Object, places: &HashMap<Vec<u8>, Object>) {
        let dict = match value {
            Object::Array(items) => return items.iter_mut().for_each(|item| visit(item, places)),
            Object::Dictionary(dict) => dict,
            Object::Stream(stream) => &mut stream.dict,
            _ => return,
        };
        let is_goto = matches!(dict.get(b"S"), Ok(Object::Name(kind)) if kind == b"GoTo");
        for (key, value) in dict.iter_mut() {
            let is_destination = key == b"Dest" || (key == b"D" && is_goto);
            match value {
                Object::Name(name) | Object::String(name, _) if is_destination => {
                    if let Some(place) = places.get(name) {
                        *value = place.clone();
                    }
                }
                _ => visit(value, places),
            }
        }
    }
    doc.objects.values_mut().for_each(|object| visit(object, &places));
}

/// Page an outline item or action leads to within the document.
fn target_page(doc: &Document, item: &Dictionary) -> Option<ObjectId> {
    let destination = item.get(b"Dest").ok().or_else(|| {
        let action = doc.dereference(item.get(b"A").ok()?).ok()?.1.as_dict().ok()?;
        action.get(b"S").and_then(Object::as_name).is_ok_and(|kind| kind == b"GoTo").then_some(())?;
        action.get(b"D").ok()
    });
    match destination {
        Some(destination) => doc.dereference(destination).ok()?.1.as_array().ok()?.first()?.as_reference().ok(),
        // Only a tag is given; it names the page of its content.
        None if !item.has(b"A") => {
            reference(doc.dereference(item.get(b"SE").ok()?).ok()?.1.as_dict().ok()?, b"Pg")
        }
        None => None,
    }
}

// --- Bookmarks -------------------------------------------------------------

/// Removes bookmarks whose page is gone, unless something remains below them.
fn prune_outline(doc: &mut Document) {
    let Some(root) = doc.catalog().ok().and_then(|catalog| reference(catalog, b"Outlines")) else {
        return;
    };
    let first = doc.get_dictionary(root).ok().and_then(|dict| reference(dict, b"First"));
    let items = prune_outline_level(doc, first, &mut HashSet::new(), 0);
    link_outline_level(doc, root, &items);
    if items.is_empty() {
        if let Ok(catalog) = doc.catalog_mut() {
            catalog.remove(b"Outlines");
            catalog.remove(b"PageMode");
        }
    }
}

fn prune_outline_level(
    doc: &mut Document,
    first: Option<ObjectId>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> Vec<ObjectId> {
    let mut kept = Vec::new();
    let mut next = first;
    while let Some(id) = next.filter(|id| depth < MAX_DEPTH && seen.insert(*id)) {
        let Ok(item) = doc.get_dictionary(id) else { break };
        next = reference(item, b"Next");
        let below = reference(item, b"First");
        let page = target_page(doc, item);
        let is_dead = page.is_some_and(|page| !doc.objects.contains_key(&page));
        let items = prune_outline_level(doc, below, seen, depth + 1);
        if is_dead && items.is_empty() {
            continue;
        }
        release_from_tags(doc, id, page.filter(|_| !is_dead));
        if is_dead {
            if let Ok(item) = doc.get_dictionary_mut(id) {
                item.remove(b"Dest");
                item.remove(b"A");
            }
        }
        link_outline_level(doc, id, &items);
        kept.push(id);
    }
    kept
}

/// A bookmark may lead to a tag instead of a place; tags are not kept.
fn release_from_tags(doc: &mut Document, item: ObjectId, page: Option<ObjectId>) {
    let Ok(item) = doc.get_dictionary_mut(item) else { return };
    if item.remove(b"SE").is_some() && !item.has(b"Dest") && !item.has(b"A") {
        if let Some(page) = page {
            item.set("Dest", vec![Object::Reference(page), "Fit".into()]);
        }
    }
}

/// Makes `items` the entries directly below `parent`.
fn link_outline_level(doc: &mut Document, parent: ObjectId, items: &[ObjectId]) {
    let count = |doc: &Document, id: ObjectId| {
        doc.get_dictionary(id).and_then(|dict| dict.get(b"Count")).and_then(Object::as_i64).unwrap_or(0)
    };
    // /Count is the number of visible entries, negative while `parent` is closed.
    let visible: i64 = items.iter().map(|id| 1 + count(doc, *id).max(0)).sum();
    let is_closed = count(doc, parent) < 0;
    for (index, id) in items.iter().enumerate() {
        let Ok(item) = doc.get_dictionary_mut(*id) else { continue };
        item.set("Parent", Object::Reference(parent));
        for (key, neighbour) in [("Prev", index.checked_sub(1)), ("Next", Some(index + 1))] {
            match neighbour.and_then(|at| items.get(at)) {
                Some(other) => item.set(key, Object::Reference(*other)),
                None => drop(item.remove(key.as_bytes())),
            }
        }
    }
    let Ok(dict) = doc.get_dictionary_mut(parent) else { return };
    match (items.first(), items.last()) {
        (Some(first), Some(last)) => {
            dict.set("First", Object::Reference(*first));
            dict.set("Last", Object::Reference(*last));
            dict.set("Count", Object::Integer(if is_closed { -visible } else { visible }));
        }
        _ => {
            for key in [b"First".as_slice(), b"Last", b"Count"] {
                dict.remove(key);
            }
        }
    }
}

/// Forgets the start page if it is gone.
fn prune_open_action(doc: &mut Document) {
    let Ok(catalog) = doc.catalog() else { return };
    let Some((_, action)) = catalog.get(b"OpenAction").ok().and_then(|v| doc.dereference(v).ok()) else {
        return;
    };
    let page = match action {
        Object::Array(place) => place.first().and_then(|page| page.as_reference().ok()),
        Object::Dictionary(_) => {
            let item = Dictionary::from_iter(vec![("A", action.clone())]);
            target_page(doc, &item)
        }
        _ => None,
    };
    if page.is_some_and(|page| !doc.objects.contains_key(&page)) {
        if let Ok(catalog) = doc.catalog_mut() {
            catalog.remove(b"OpenAction");
        }
    }
}

// --- Forms -----------------------------------------------------------------

/// Removes fields that were only shown on pages that are gone.
fn prune_form(doc: &mut Document, on_dropped: &HashSet<ObjectId>, on_kept: &HashSet<ObjectId>) {
    let Some(form) = catalog_entry(doc, b"AcroForm") else { return };
    let Some(dict) = form.get(doc) else { return };
    let (fields, calculated) = (array(doc, dict, b"Fields"), array(doc, dict, b"CO"));
    let mut lost: HashSet<ObjectId> = on_dropped.difference(on_kept).copied().collect();
    let fields = prune_fields(doc, fields, &mut lost, &mut HashSet::new(), 0);
    if fields.is_empty() {
        if let Ok(catalog) = doc.catalog_mut() {
            catalog.remove(b"AcroForm");
        }
        return;
    }
    let calculated: Vec<Object> = calculated
        .into_iter()
        .filter(|field| !field.as_reference().is_ok_and(|id| lost.contains(&id)))
        .collect();
    if let Some(dict) = form.get_mut(doc) {
        dict.set("Fields", fields);
        // XFA repeats the values of the whole form.
        dict.remove(b"XFA");
        dict.remove(b"CO");
        if !calculated.is_empty() {
            dict.set("CO", calculated);
        }
    }
}

fn prune_fields(
    doc: &mut Document,
    fields: Vec<Object>,
    lost: &mut HashSet<ObjectId>,
    seen: &mut HashSet<ObjectId>,
    depth: usize,
) -> Vec<Object> {
    let mut kept = Vec::with_capacity(fields.len());
    for field in fields {
        let Ok(id) = field.as_reference() else {
            kept.push(field);
            continue;
        };
        if depth >= MAX_DEPTH || !seen.insert(id) {
            continue;
        }
        let kids = doc.get_dictionary(id).map(|dict| array(doc, dict, b"Kids")).unwrap_or_default();
        if !kids.is_empty() {
            let kids = prune_fields(doc, kids, lost, seen, depth + 1);
            if kids.is_empty() {
                lost.insert(id);
            } else if let Ok(dict) = doc.get_dictionary_mut(id) {
                dict.set("Kids", kids);
            }
        }
        if !lost.contains(&id) {
            kept.push(field);
        }
    }
    kept
}

// --- Shared resources and editor data --------------------------------------

/// Some programs list the images of all pages in one dictionary. Entries that
/// only the dropped pages used would keep those images in the file.
fn filter_shared_resources(
    source: &Document,
    out: &mut Document,
    dropped: &HashSet<ObjectId>,
    order: &[ObjectId],
) {
    let entries = |id: ObjectId| {
        let resources = page_resources(source, id);
        NAMED_RESOURCES
            .iter()
            .filter_map(move |key| resources.as_ref()?.child(source, key))
            .collect::<Vec<DictLoc>>()
    };
    let used_by_dropped: HashSet<DictLoc> = dropped.iter().flat_map(|id| entries(*id)).collect();
    let affected: Vec<ObjectId> = order
        .iter()
        .copied()
        .filter(|id| entries(*id).iter().any(|loc| used_by_dropped.contains(loc)))
        .collect();
    if !affected.is_empty() {
        drop_unused_entries(out, &affected, &[""]);
    }
}

/// PDFKit's editable annotations are stored by page number in screen
/// coordinates. They follow their pages; if one of those pages is turned or
/// repeated they no longer fit, and all of them become fixed page content.
fn renumber_editor_data(source: &Document, out: &mut Document, all: &[ObjectId], picks: &[Pick]) {
    let stored = source
        .catalog()
        .ok()
        .and_then(|catalog| reference(catalog, b"PDFKit_EditorData"))
        .and_then(|id| source.get_object(id).ok()?.as_stream().ok())
        .and_then(decoded_content)
        .and_then(|json| serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&json).ok());

    let renumbered = stored.and_then(|by_page| {
        let mut moved = serde_json::Map::new();
        let mut seen = HashSet::new();
        for (index, (id, turn)) in picks.iter().enumerate() {
            let number = all.iter().position(|page| page == id)? + 1;
            let Some(items) = by_page.get(&number.to_string()) else { continue };
            if items.as_array().is_some_and(|items| items.is_empty()) {
                continue;
            }
            if turn % 360 != 0 || !seen.insert(id) {
                return None;
            }
            moved.insert((index + 1).to_string(), items.clone());
        }
        (!moved.is_empty()).then_some(moved)
    });
    let data = renumbered
        .and_then(|by_page| serde_json::to_vec(&by_page).ok())
        .map(|json| out.add_object(Stream::new(Dictionary::new(), json)));

    let drawn: HashSet<ObjectId> = out.page_iter().flat_map(|id| page_content_refs(out, id)).collect();
    let Ok(catalog) = out.catalog_mut() else { return };
    let Some(data) = data else {
        catalog.remove(b"PDFKit_EditorData");
        catalog.remove(b"PDFKit_OverlayStreams");
        return;
    };
    catalog.set("PDFKit_EditorData", Object::Reference(data));
    if let Ok(Object::Array(streams)) = catalog.get_mut(b"PDFKit_OverlayStreams") {
        streams.retain(|stream| stream.as_reference().is_ok_and(|id| drawn.contains(&id)));
    }
}

// --- Joining documents -----------------------------------------------------

/// Joins documents one after the other.
pub struct Joiner {
    target: Document,
    pages_id: ObjectId,
    /// Page tree roots of the sources, which keep their inherited attributes.
    kids: Vec<ObjectId>,
    page_count: usize,
    bookmarks: Vec<ObjectId>,
    attachments: BTreeMap<Vec<u8>, Object>,
    form: Dictionary,
    fields: Vec<Object>,
    calculated: Vec<Object>,
    field_names: HashSet<Vec<u8>>,
    layers: BTreeMap<&'static str, Vec<Object>>,
}

impl Joiner {
    pub fn new() -> Self {
        let mut target = Document::with_version("1.7");
        let pages_id = target.new_object_id();
        Self {
            target,
            pages_id,
            kids: Vec::new(),
            page_count: 0,
            bookmarks: Vec::new(),
            attachments: BTreeMap::new(),
            form: Dictionary::new(),
            fields: Vec::new(),
            calculated: Vec::new(),
            field_names: HashSet::new(),
            layers: BTreeMap::new(),
        }
    }

    /// Appends all pages of `source`, together with its bookmarks, form
    /// fields, layers and attachments.
    pub fn append(&mut self, mut source: Document) -> Result<(), PdfError> {
        let page_count = source.page_iter().count();
        if page_count == 0 {
            return Ok(());
        }
        // No object of the source may have an id that is already taken.
        source.renumber_objects_with(self.target.max_id + 1);
        resolve_named_destinations(&mut source);

        let tree = source.catalog()?.get(b"Pages")?.as_reference()?;
        source.get_dictionary_mut(tree)?.set("Parent", Object::Reference(self.pages_id));
        self.kids.push(tree);
        self.page_count += page_count;

        self.take_bookmarks(&mut source);
        self.take_attachments(&source);
        self.take_layers(&source);
        self.take_form(&mut source);

        self.target.max_id = self.target.max_id.max(source.max_id);
        self.target.objects.extend(source.objects);
        Ok(())
    }

    pub fn page_count(&self) -> usize {
        self.page_count
    }

    pub fn finish(mut self) -> Document {
        let doc = &mut self.target;
        let tree = pages_node(&self.kids, self.page_count);
        doc.objects.insert(self.pages_id, Object::Dictionary(tree));
        let mut catalog = Dictionary::from_iter(vec![
            ("Type", Object::Name(b"Catalog".to_vec())),
            ("Pages", Object::Reference(self.pages_id)),
        ]);
        if !self.bookmarks.is_empty() {
            let root = doc.add_object(Dictionary::from_iter(vec![("Type", "Outlines".into())]));
            link_outline_level(doc, root, &self.bookmarks);
            catalog.set("Outlines", Object::Reference(root));
        }
        if !self.attachments.is_empty() {
            let names: Vec<Object> = self
                .attachments
                .into_iter()
                .flat_map(|(name, file)| [Object::String(name, lopdf::StringFormat::Literal), file])
                .collect();
            let tree = Dictionary::from_iter(vec![("Names", names.into())]);
            catalog.set("Names", Dictionary::from_iter(vec![("EmbeddedFiles", tree.into())]));
        }
        if !self.fields.is_empty() {
            self.form.set("Fields", self.fields);
            if !self.calculated.is_empty() {
                self.form.set("CO", self.calculated);
            }
            catalog.set("AcroForm", self.form);
        }
        if let Some(groups) = self.layers.remove("OCGs") {
            let setup = Dictionary::from_iter(self.layers.into_iter().map(|(key, items)| (key, items.into())));
            let layers = Dictionary::from_iter(vec![("OCGs", groups.into()), ("D", setup.into())]);
            catalog.set("OCProperties", layers);
        }
        let catalog = doc.add_object(catalog);
        doc.trailer.set("Root", Object::Reference(catalog));
        prune_unreachable(doc);
        self.target
    }

    fn take_bookmarks(&mut self, source: &mut Document) {
        let root = source.catalog().ok().and_then(|catalog| reference(catalog, b"Outlines"));
        let first = root.and_then(|id| reference(source.get_dictionary(id).ok()?, b"First"));
        // Also drops entries whose page the source did not have in the first place.
        self.bookmarks.extend(prune_outline_level(source, first, &mut HashSet::new(), 0));
    }

    fn take_attachments(&mut self, source: &Document) {
        let Some(names) = catalog_entry(source, b"Names").and_then(|loc| loc.get(source)) else { return };
        let Ok(root) = names.get(b"EmbeddedFiles") else { return };
        for (mut name, file) in name_tree(source, root) {
            // The names are only sort keys; viewers show the one in the file entry.
            while self.attachments.contains_key(&name) {
                name.extend(b" +");
            }
            self.attachments.insert(name, file);
        }
    }

    /// Without this, layers that were switched off would become visible.
    fn take_layers(&mut self, source: &Document) {
        let Some(layers) = catalog_entry(source, b"OCProperties") else { return };
        let Some(groups) = layers.get(source).map(|dict| array(source, dict, b"OCGs")) else { return };
        let setup = layers.child(source, b"D").and_then(|loc| loc.get(source));
        let entry = |key: &[u8]| setup.map(|dict| array(source, dict, key)).unwrap_or_default();
        let starts_off = setup
            .and_then(|dict| dict.get(b"BaseState").and_then(Object::as_name).ok())
            .is_some_and(|state| state == b"OFF");
        let on = entry(b"ON");
        let off = if starts_off {
            groups.iter().filter(|group| !on.contains(group)).cloned().collect()
        } else {
            entry(b"OFF")
        };
        for (key, items) in [
            ("OCGs", groups),
            ("ON", on),
            ("OFF", off),
            ("Order", entry(b"Order")),
            ("Locked", entry(b"Locked")),
            ("RBGroups", entry(b"RBGroups")),
            ("AS", entry(b"AS")),
        ] {
            self.layers.entry(key).or_default().extend(items);
        }
    }

    fn take_form(&mut self, source: &mut Document) {
        let Some(loc) = catalog_entry(source, b"AcroForm") else { return };
        let Some(form) = loc.get(source).cloned() else { return };
        for field in array(source, &form, b"Fields") {
            let id = match field {
                Object::Reference(id) => id,
                Object::Dictionary(dict) => source.add_object(dict),
                _ => continue,
            };
            let Ok(dict) = source.get_dictionary_mut(id) else { continue };
            // Fields with the same name would share one value from now on.
            if let Ok(Object::String(name, _)) = dict.get_mut(b"T") {
                let original = name.clone();
                let mut suffix = 2;
                while !self.field_names.insert(name.clone()) {
                    *name = with_suffix(&original, suffix);
                    suffix += 1;
                }
            }
            // Defaults of this form, in case another file sets different ones.
            for key in [b"DA".as_slice(), b"Q"] {
                if let (false, Ok(value)) = (dict.has(key), form.get(key)) {
                    dict.set(key, value.clone());
                }
            }
            self.fields.push(Object::Reference(id));
        }
        self.calculated.extend(array(source, &form, b"CO"));
        for key in [b"DA".as_slice(), b"NeedAppearances"] {
            if let (false, Ok(value)) = (self.form.has(key), form.get(key)) {
                self.form.set(key, value.clone());
            }
        }
        if let Some(resources) = loc.child(source, b"DR") {
            self.take_form_resources(source, &resources);
        }
        remove_signatures(source);
    }

    /// Fonts for filling in the fields; the first file wins if names clash.
    fn take_form_resources(&mut self, source: &Document, resources: &DictLoc) {
        let mut joined = self.form.get(b"DR").and_then(Object::as_dict).cloned().unwrap_or_default();
        for key in NAMED_RESOURCES {
            let Some(entries) = resources.child(source, key).and_then(|loc| loc.get(source)) else { continue };
            let mut known = joined.get(key).and_then(Object::as_dict).cloned().unwrap_or_default();
            for (name, value) in entries.iter().filter(|(name, _)| !joined.get(key).and_then(Object::as_dict).is_ok_and(|d| d.has(name))) {
                known.set(name.clone(), value.clone());
            }
            joined.set(key, known);
        }
        self.form.set("DR", joined);
    }
}

/// Appends `_2` to a field name, which is Latin or UTF-16 text.
fn with_suffix(name: &[u8], number: usize) -> Vec<u8> {
    let is_utf16 = name.starts_with(&[0xFE, 0xFF]);
    let suffix = format!("_{number}").into_bytes().into_iter();
    let mut out = name.to_vec();
    if is_utf16 {
        out.extend(suffix.flat_map(|byte| [0, byte]));
    } else {
        out.extend(suffix);
    }
    out
}

/// A signature covers the bytes of its own file, so it cannot be carried over.
/// The picture stays; only the value that viewers would report as broken goes.
fn remove_signatures(doc: &mut Document) {
    for object in doc.objects.values_mut() {
        let Ok(dict) = object.as_dict_mut() else { continue };
        if dict.get(b"FT").and_then(Object::as_name).is_ok_and(|kind| kind == b"Sig") {
            dict.remove(b"V");
        }
    }
}
