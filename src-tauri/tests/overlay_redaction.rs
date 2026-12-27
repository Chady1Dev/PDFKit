//! Redaction, overlay placement, Unicode watermark and overlay text tests.
//!
//! Leak checks look at every object of the saved file with streams decoded,
//! not only at what is still reachable from the redacted page.

use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use pdfkit_lib::commands::annotate::{
    add_page_numbers, add_watermark, apply_overlays, read_editor_document, remove_watermark_doc,
    OverlayText, PageOverlay, WatermarkZones,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pdfkit_redact_{}_{}_{}",
        name,
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::block_on(future)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name(value: &str) -> Object {
    Object::Name(value.as_bytes().to_vec())
}

fn dict(entries: Vec<(&str, Object)>) -> Dictionary {
    Dictionary::from_iter(entries)
}

fn rect(values: [i64; 4]) -> Object {
    Object::Array(values.iter().map(|v| Object::Integer(*v)).collect())
}

fn png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(width, height, image::Rgba(color));
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    buf.into_inner()
}

/// Small document builder: pages are added one by one, `finish` writes it.
struct Builder {
    doc: Document,
    pages_id: ObjectId,
    pages: Vec<ObjectId>,
    pages_node: Dictionary,
    catalog: Dictionary,
}

impl Builder {
    fn new() -> Self {
        let mut doc = Document::with_version("1.7");
        let pages_id = doc.new_object_id();
        Self {
            doc,
            pages_id,
            pages: Vec::new(),
            pages_node: Dictionary::new(),
            catalog: Dictionary::new(),
        }
    }

    fn page(&mut self, content: &str, extra: Vec<(&str, Object)>) -> ObjectId {
        let content = self
            .doc
            .add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let mut page = dict(vec![
            ("Type", name("Page")),
            ("Parent", Object::Reference(self.pages_id)),
            ("MediaBox", rect([0, 0, 200, 300])),
            ("Contents", Object::Reference(content)),
        ]);
        for (key, value) in extra {
            page.set(key, value);
        }
        let id = self.doc.add_object(page);
        self.pages.push(id);
        id
    }

    /// Image whose (fake JPEG) data is just a recognizable marker.
    fn image(&mut self, marker: &str) -> Object {
        Object::Reference(self.doc.add_object(Stream::new(
            dict(vec![
                ("Type", name("XObject")),
                ("Subtype", name("Image")),
                ("Width", 1.into()),
                ("Height", 1.into()),
                ("ColorSpace", name("DeviceGray")),
                ("BitsPerComponent", 8.into()),
                ("Filter", name("DCTDecode")),
            ]),
            marker.as_bytes().to_vec(),
        )))
    }

    fn form(&mut self, content: &str, resources: Option<Dictionary>) -> Object {
        let mut form = dict(vec![
            ("Type", name("XObject")),
            ("Subtype", name("Form")),
            ("BBox", rect([0, 0, 200, 300])),
        ]);
        if let Some(resources) = resources {
            form.set("Resources", resources);
        }
        Object::Reference(
            self.doc
                .add_object(Stream::new(form, content.as_bytes().to_vec())),
        )
    }

    fn finish(mut self, path: &Path) {
        let kids = self.pages.iter().map(|id| Object::Reference(*id)).collect();
        self.pages_node.set("Type", name("Pages"));
        self.pages_node
            .set("Count", Object::Integer(self.pages.len() as i64));
        self.pages_node.set("Kids", Object::Array(kids));
        self.doc
            .objects
            .insert(self.pages_id, Object::Dictionary(self.pages_node));
        self.catalog.set("Type", name("Catalog"));
        self.catalog.set("Pages", Object::Reference(self.pages_id));
        let catalog = self.doc.add_object(self.catalog);
        self.doc.trailer.set("Root", catalog);
        self.doc.compress();
        self.doc.save(path).unwrap();
    }
}

/// Every string, name and decoded stream of the file, reachable or not.
fn all_data(path: &Path) -> String {
    fn collect(value: &Object, out: &mut Vec<u8>) {
        match value {
            Object::String(bytes, _) | Object::Name(bytes) => {
                out.extend(bytes);
                if bytes.starts_with(&[0xFE, 0xFF]) {
                    // UTF-16BE text as plain Latin-1 for searching
                    out.extend(bytes[2..].chunks_exact(2).map(|pair| pair[1]));
                }
                out.push(b'\n');
            }
            Object::Array(items) => items.iter().for_each(|v| collect(v, out)),
            Object::Dictionary(dict) => dict.iter().for_each(|(k, v)| {
                out.extend(k);
                out.push(b'\n');
                collect(v, out);
            }),
            Object::Stream(stream) => {
                collect(&Object::Dictionary(stream.dict.clone()), out);
                out.extend(&stream.content);
                out.extend(stream.decompressed_content().unwrap_or_default());
                out.push(b'\n');
            }
            _ => {}
        }
    }
    let doc = Document::load(path).unwrap();
    let mut out = std::fs::read(path).unwrap();
    collect(&Object::Dictionary(doc.trailer.clone()), &mut out);
    doc.objects
        .values()
        .for_each(|object| collect(object, &mut out));
    String::from_utf8_lossy(&out).into_owned()
}

fn redact(input: &Path, output: &Path, pages: &[u32]) {
    let overlays = pages
        .iter()
        .map(|page| PageOverlay {
            page: *page,
            png_data: png(20, 30, [0, 0, 0, 255]),
            replace_page_content: true,
            ..Default::default()
        })
        .collect();
    apply_overlays(input, None, output, overlays, None).unwrap();
}

/// `gone` must be present in the source and nowhere in the output.
fn assert_traces(source: &Path, path: &Path, gone: &[&str], kept: &[&str]) {
    let before = all_data(source);
    for secret in gone {
        assert!(before.contains(secret), "{secret} never was in {source:?}");
    }
    let data = all_data(path);
    for secret in gone {
        assert!(
            !data.contains(secret),
            "{secret} is still recoverable from {path:?}"
        );
    }
    for needed in kept {
        assert!(data.contains(needed), "{needed} was lost from {path:?}");
    }
}

/// Resource object a page really resolves for `/category /name`.
fn page_resource<'a>(
    doc: &'a Document,
    page: u32,
    category: &str,
    name: &str,
) -> Option<&'a Object> {
    let mut current = doc.get_pages()[&page];
    let resources = loop {
        let node = doc.get_dictionary(current).ok()?;
        match node.get_deref(b"Resources", doc) {
            Ok(found) => break found.as_dict().ok()?,
            Err(_) => current = node.get(b"Parent").ok()?.as_reference().ok()?,
        }
    };
    let entries = resources
        .get_deref(category.as_bytes(), doc)
        .ok()?
        .as_dict()
        .ok()?;
    entries.get_deref(name.as_bytes(), doc).ok()
}

fn page_content(path: &Path, page: u32) -> String {
    let doc = Document::load(path).unwrap();
    String::from_utf8_lossy(&doc.get_page_content(doc.get_pages()[&page])).into_owned()
}

// --- Redaction ---------------------------------------------------------------

#[test]
fn redaction_removes_scanned_image_and_keeps_geometry() {
    let ws = workspace("scan");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    let scan = b.image("SCAN-PAGE-1");
    let thumb = b.image("THUMB-PAGE-1");
    let other = b.image("SCAN-PAGE-2");
    let xmp = b
        .doc
        .add_object(Stream::new(Dictionary::new(), b"XMP-PAGE-1".to_vec()));
    let resources =
        |image| Object::Dictionary(dict(vec![("XObject", dict(vec![("Im1", image)]).into())]));
    b.page(
        "q 200 0 0 300 0 0 cm /Im1 Do Q",
        vec![
            ("Resources", resources(scan)),
            ("Thumb", thumb),
            ("Metadata", Object::Reference(xmp)),
            (
                "PieceInfo",
                dict(vec![("App", Object::string_literal("PIECE-PAGE-1"))]).into(),
            ),
            ("CropBox", rect([10, 20, 190, 280])),
            ("Rotate", 90.into()),
            ("UserUnit", 2.into()),
        ],
    );
    b.page(
        "q 200 0 0 300 0 0 cm /Im1 Do Q",
        vec![("Resources", resources(other))],
    );
    b.finish(&src);

    redact(&src, &out, &[1]);
    assert_traces(
        &src,
        &out,
        &["SCAN-PAGE-1", "THUMB-PAGE-1", "XMP-PAGE-1", "PIECE-PAGE-1"],
        &["SCAN-PAGE-2"],
    );
    let doc = Document::load(&out).unwrap();
    assert!(page_resource(&doc, 2, "XObject", "Im1").is_some());
    let page = doc.get_dictionary(doc.get_pages()[&1]).unwrap();
    let mut keys: Vec<String> = page
        .iter()
        .map(|(key, _)| String::from_utf8_lossy(key).into_owned())
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "Contents",
            "CropBox",
            "MediaBox",
            "Parent",
            "Resources",
            "Rotate",
            "Type",
            "UserUnit"
        ]
    );
}

#[test]
fn redaction_cleans_inherited_and_shared_resources() {
    for indirect in [false, true] {
        let ws = workspace("shared");
        let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
        let mut b = Builder::new();
        let images = dict(vec![
            ("Im1", b.image("ONLY-PAGE-1")),
            ("Im2", b.image("ONLY-PAGE-2")),
            ("Im3", b.image("USED-BY-NOBODY")),
            ("Logo", b.image("LOGO-ON-BOTH")),
        ]);
        // A property list written inline in the shared dictionary
        let properties = dict(vec![
            (
                "P1",
                dict(vec![(
                    "ActualText",
                    Object::string_literal("ACTUAL-PAGE-1"),
                )])
                .into(),
            ),
            (
                "P2",
                dict(vec![(
                    "ActualText",
                    Object::string_literal("ACTUAL-PAGE-2"),
                )])
                .into(),
            ),
        ]);
        let resources = dict(vec![
            ("XObject", images.into()),
            ("Properties", properties.into()),
        ]);
        let resources = if indirect {
            Object::Reference(b.doc.add_object(resources))
        } else {
            resources.into()
        };
        b.pages_node.set("Resources", resources);
        b.page("/Span /P1 BDC /Im1 Do EMC /Logo Do", vec![]);
        b.page("/Span /P2 BDC /Im2 Do EMC /Logo Do", vec![]);
        b.finish(&src);

        redact(&src, &out, &[1]);
        assert_traces(
            &src,
            &out,
            &["ONLY-PAGE-1", "USED-BY-NOBODY", "ACTUAL-PAGE-1"],
            &["ONLY-PAGE-2", "LOGO-ON-BOTH", "ACTUAL-PAGE-2"],
        );
        let doc = Document::load(&out).unwrap();
        for image in ["Im2", "Logo"] {
            assert!(
                page_resource(&doc, 2, "XObject", image).is_some(),
                "{image} (indirect: {indirect})"
            );
        }

        // No page left that needs the inherited dictionary
        redact(&src, &out, &[1, 2]);
        assert_traces(
            &src,
            &out,
            &[
                "ONLY-PAGE-1",
                "ONLY-PAGE-2",
                "LOGO-ON-BOTH",
                "ACTUAL-PAGE-2",
            ],
            &[],
        );
    }
}

#[test]
fn redaction_removes_text_in_form_xobjects() {
    let ws = workspace("forms_xobject");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    let image = b.image("IMAGE-IN-FORM");
    let inner = b.form(
        "BT (INNER-SECRET) Tj ET /Im Do",
        Some(dict(vec![(
            "XObject",
            dict(vec![("Im", image.clone())]).into(),
        )])),
    );
    let outer = b.form(
        "BT (OUTER-SECRET) Tj ET /Fm Do",
        Some(dict(vec![("XObject", dict(vec![("Fm", inner)]).into())])),
    );
    // Listed by page 2, never drawn there, yet leading to the secret image
    let unused = b.form(
        "/Im Do",
        Some(dict(vec![("XObject", dict(vec![("Im", image)]).into())])),
    );
    // Page 2 draws through every indirect route a viewer follows
    let mask = b.form("BT (MASK-PAGE-2) Tj ET", None);
    let state = dict(vec![(
        "SMask",
        dict(vec![("S", name("Luminosity")), ("G", mask)]).into(),
    )]);
    let mut pattern = Stream::new(
        dict(vec![
            ("PatternType", 1.into()),
            ("BBox", rect([0, 0, 9, 9])),
        ]),
        b"BT (PATTERN-PAGE-2) Tj ET".to_vec(),
    );
    pattern.dict.set("Resources", Dictionary::new());
    let pattern = Object::Reference(b.doc.add_object(pattern));
    let visible = b.form("BT (FORM-PAGE-2) Tj ET /Shared Do", None);
    let shared = b.form("BT (NESTED-PAGE-2) Tj ET", None);
    let appearance = b.form("BT (STAMP-PAGE-2) Tj ET /ViaAnnot Do", None);
    let via_annotation = b.form("BT (VIA-ANNOT-PAGE-2) Tj ET", None);
    let stamp = b.doc.add_object(dict(vec![
        ("Type", name("Annot")),
        ("Subtype", name("Stamp")),
        ("Rect", rect([0, 0, 9, 9])),
        ("AP", dict(vec![("N", appearance)]).into()),
    ]));
    let resources = b.doc.add_object(dict(vec![
        (
            "XObject",
            dict(vec![
                ("Secret", outer),
                ("Unused", unused),
                ("Visible", visible),
                ("Shared", shared),
                ("ViaAnnot", via_annotation),
            ])
            .into(),
        ),
        ("ExtGState", dict(vec![("GS", state.into())]).into()),
        ("Pattern", dict(vec![("Pt", pattern)]).into()),
    ]));
    b.page(
        "/Secret Do",
        vec![("Resources", Object::Reference(resources))],
    );
    b.page(
        "/GS gs /Pattern cs /Pt scn 0 0 9 9 re f /Visible Do",
        vec![
            ("Resources", Object::Reference(resources)),
            ("Annots", Object::Array(vec![Object::Reference(stamp)])),
        ],
    );
    b.finish(&src);

    redact(&src, &out, &[1]);
    assert_traces(
        &src,
        &out,
        &["OUTER-SECRET", "INNER-SECRET", "IMAGE-IN-FORM"],
        &[
            "MASK-PAGE-2",
            "PATTERN-PAGE-2",
            "FORM-PAGE-2",
            "NESTED-PAGE-2",
            "STAMP-PAGE-2",
            "VIA-ANNOT-PAGE-2",
        ],
    );
}

#[test]
fn redaction_with_undecodable_neighbour_keeps_its_images() {
    let ws = workspace("opaque");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    let images = dict(vec![
        ("Im1", b.image("ONLY-PAGE-1")),
        ("Im2", b.image("ONLY-PAGE-2")),
    ]);
    b.pages_node
        .set("Resources", dict(vec![("XObject", images.into())]));
    b.page("/Im1 Do", vec![]);
    let second = b.page("", vec![]);
    // Content this library cannot read, so nobody knows which image it draws
    let hex = b.doc.add_object(Stream::new(
        dict(vec![("Filter", name("ASCIIHexDecode"))]),
        b"2F496D3220446F>".to_vec(),
    ));
    b.doc
        .get_dictionary_mut(second)
        .unwrap()
        .set("Contents", Object::Reference(hex));
    b.finish(&src);

    redact(&src, &out, &[1]);
    assert_traces(&src, &out, &["ONLY-PAGE-1"], &["ONLY-PAGE-2"]);
}

#[test]
fn redaction_removes_form_field_values() {
    let ws = workspace("fields");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    let first = b.page("", vec![]);
    let second = b.page("", vec![]);

    let widget = |b: &mut Builder, page: ObjectId, appearance: &str, extra: Vec<(&str, Object)>| {
        let stream = b.form(&format!("BT ({appearance}) Tj ET"), None);
        let mut widget = dict(vec![
            ("Type", name("Annot")),
            ("Subtype", name("Widget")),
            ("Rect", rect([0, 0, 50, 10])),
            ("P", Object::Reference(page)),
            ("AP", dict(vec![("N", stream)]).into()),
        ]);
        for (key, value) in extra {
            widget.set(key, value);
        }
        b.doc.add_object(widget)
    };
    let field = |title: &str, value: &str| {
        vec![
            ("FT", name("Tx")),
            ("T", Object::string_literal(title)),
            ("V", Object::string_literal(value)),
        ]
    };

    // Field merged with its widget
    let merged = widget(&mut b, first, "AP-MERGED", field("merged", "V-MERGED"));
    // The value sits on the parent, the only widget is on page 1
    let parent = b.doc.new_object_id();
    let kid = widget(
        &mut b,
        first,
        "AP-KID",
        vec![("Parent", Object::Reference(parent))],
    );
    let rich = b
        .doc
        .add_object(Stream::new(Dictionary::new(), b"RICH-PARENT".to_vec()));
    let mut parent_dict = dict(field("parent", "V-PARENT"));
    parent_dict.set("RV", Object::Reference(rich));
    parent_dict.set("Kids", Object::Array(vec![Object::Reference(kid)]));
    b.doc.set_object(parent, parent_dict);
    // In the field tree, but missing from the page's /Annots
    let orphan = widget(&mut b, first, "AP-ORPHAN", field("orphan", "V-ORPHAN"));
    // Shown on both pages
    let both = b.doc.new_object_id();
    let both_1 = widget(
        &mut b,
        first,
        "AP-BOTH-1",
        vec![("Parent", Object::Reference(both))],
    );
    let both_2 = widget(
        &mut b,
        second,
        "AP-BOTH-2",
        vec![("Parent", Object::Reference(both))],
    );
    let mut both_dict = dict(field("both", "V-BOTH"));
    both_dict.set(
        "Kids",
        Object::Array(vec![Object::Reference(both_1), Object::Reference(both_2)]),
    );
    b.doc.set_object(both, both_dict);
    // Only on page 2
    let other = widget(&mut b, second, "AP-OTHER", field("other", "V-OTHER"));

    let refs =
        |ids: &[ObjectId]| Object::Array(ids.iter().map(|id| Object::Reference(*id)).collect());
    b.doc
        .get_dictionary_mut(first)
        .unwrap()
        .set("Annots", refs(&[merged, kid, both_1]));
    b.doc
        .get_dictionary_mut(second)
        .unwrap()
        .set("Annots", refs(&[both_2, other]));
    let xfa = b.doc.add_object(Stream::new(
        Dictionary::new(),
        b"<xfa>V-MERGED</xfa>".to_vec(),
    ));
    let form = b.doc.add_object(dict(vec![
        ("Fields", refs(&[merged, parent, orphan, both, other])),
        ("CO", refs(&[merged, other])),
        ("XFA", Object::Reference(xfa)),
    ]));
    b.catalog.set("AcroForm", Object::Reference(form));
    b.finish(&src);

    redact(&src, &out, &[1]);
    assert_traces(
        &src,
        &out,
        &[
            "V-MERGED",
            "AP-MERGED",
            "V-PARENT",
            "RICH-PARENT",
            "AP-KID",
            "V-ORPHAN",
            "AP-ORPHAN",
            "AP-BOTH-1",
            "<xfa>",
        ],
        &["V-BOTH", "AP-BOTH-2", "V-OTHER", "AP-OTHER"],
    );
    let doc = Document::load(&out).unwrap();
    let ids = pdfkit_lib::commands::forms::field_ids(&doc);
    let titles: Vec<&[u8]> = ids
        .iter()
        .map(|id| {
            doc.get_dictionary(*id)
                .unwrap()
                .get(b"T")
                .unwrap()
                .as_str()
                .unwrap()
        })
        .collect();
    assert_eq!(titles, [b"both".as_slice(), b"other"]);
    let kids = doc
        .get_dictionary(ids[0])
        .unwrap()
        .get(b"Kids")
        .unwrap()
        .as_array()
        .unwrap();
    assert_eq!(kids.len(), 1);
}

#[test]
fn redaction_removes_tags_metadata_and_bookmark_titles() {
    let ws = workspace("tags");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    let mut pages = Vec::new();
    for _ in 0..5 {
        pages.push(b.page("BT (body) Tj ET", vec![("StructParents", 0.into())]));
    }
    let fit = |page: ObjectId| Object::Array(vec![Object::Reference(page), name("Fit")]);

    // Structure tree with replacement text
    let root = b.doc.new_object_id();
    let element = b.doc.add_object(dict(vec![
        ("S", name("P")),
        ("P", Object::Reference(root)),
        ("Pg", Object::Reference(pages[1])),
        ("K", 0.into()),
        ("ActualText", Object::string_literal("TAG-ACTUAL-TEXT")),
    ]));
    b.doc.set_object(
        root,
        dict(vec![
            ("Type", name("StructTreeRoot")),
            ("K", Object::Reference(element)),
        ]),
    );
    b.catalog.set("StructTreeRoot", Object::Reference(root));
    // A surviving link with a structure destination (PDF 2.0)
    let jump = dict(vec![
        ("S", name("GoTo")),
        ("D", fit(pages[0])),
        (
            "SD",
            Object::Array(vec![Object::Reference(element), name("Fit")]),
        ),
    ]);
    let link = b
        .doc
        .add_object(dict(vec![("Subtype", name("Link")), ("A", jump.into())]));
    b.doc
        .get_dictionary_mut(pages[3])
        .unwrap()
        .set("Annots", Object::Array(vec![Object::Reference(link)]));
    b.catalog
        .set("MarkInfo", dict(vec![("Marked", true.into())]));
    b.catalog.set(
        "PieceInfo",
        dict(vec![("App", Object::string_literal("CATALOG-PIECE"))]),
    );
    let xmp = b
        .doc
        .add_object(Stream::new(Dictionary::new(), b"XMP-TITLE".to_vec()));
    b.catalog.set("Metadata", Object::Reference(xmp));
    let info = b
        .doc
        .add_object(dict(vec![("Title", Object::string_literal("INFO-TITLE"))]));
    b.doc.trailer.set("Info", info);

    // One bookmark per way of pointing at page 2, plus one for page 3
    let leaf = b.doc.add_object(dict(vec![(
        "Names",
        Object::Array(vec![
            Object::string_literal("tree"),
            dict(vec![("D", fit(pages[1]))]).into(),
        ]),
    )]));
    let tree = dict(vec![("Kids", Object::Array(vec![Object::Reference(leaf)]))]);
    b.catalog.set("Names", dict(vec![("Dests", tree.into())]));
    b.catalog.set("Dests", dict(vec![("old", fit(pages[1]))]));
    let go_to = dict(vec![("S", name("GoTo")), ("D", fit(pages[1]))]);
    let targets: Vec<(&str, Object)> = vec![
        ("Dest", fit(pages[1])),
        ("A", go_to.into()),
        ("Dest", Object::string_literal("tree")),
        ("Dest", name("old")),
        ("SE", Object::Reference(element)),
        ("Dest", fit(pages[2])),
    ];
    let outline = b.doc.new_object_id();
    let ids: Vec<ObjectId> = targets.iter().map(|_| b.doc.new_object_id()).collect();
    for (i, (key, target)) in targets.into_iter().enumerate() {
        let mut item = dict(vec![
            ("Title", Object::string_literal(format!("HEADING-{i}"))),
            ("Parent", Object::Reference(outline)),
            (key, target),
        ]);
        if let Some(next) = ids.get(i + 1) {
            item.set("Next", Object::Reference(*next));
        }
        b.doc.set_object(ids[i], item);
    }
    b.doc
        .set_object(outline, dict(vec![("First", Object::Reference(ids[0]))]));
    b.catalog.set("Outlines", Object::Reference(outline));
    b.finish(&src);

    redact(&src, &out, &[2]);
    assert_traces(
        &src,
        &out,
        &[
            "TAG-ACTUAL-TEXT",
            "CATALOG-PIECE",
            "XMP-TITLE",
            "INFO-TITLE",
            "HEADING-0",
            "HEADING-1",
            "HEADING-2",
            "HEADING-3",
            "HEADING-4",
            "StructTreeRoot",
            "MarkInfo",
        ],
        &["HEADING-5", "Sayfa 2"],
    );
    assert_eq!(page_content(&out, 3).trim(), "BT (body) Tj ET");
}

#[test]
fn redaction_never_fails_silently() {
    let ws = workspace("silent");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    b.page("BT (SECRET) Tj ET", vec![]);
    b.finish(&src);
    for (page, png_data) in [(1, Vec::new()), (7, png(1, 1, [0; 4]))] {
        let overlay = PageOverlay {
            page,
            png_data,
            replace_page_content: true,
            ..Default::default()
        };
        assert!(apply_overlays(&src, None, &out, vec![overlay], None).is_err());
        assert!(!out.exists());
    }
}

#[test]
fn overlay_after_redaction_keeps_the_flattened_page() {
    let ws = workspace("resave");
    let (src, first, second) = (
        ws.join("src.pdf"),
        ws.join("first.pdf"),
        ws.join("second.pdf"),
    );
    let mut b = Builder::new();
    b.page("BT (SECRET) Tj ET", vec![]);
    b.finish(&src);

    let mark = |png_data| PageOverlay {
        page: 1,
        png_data,
        bbox: Some([5.0, 5.0, 10.0, 10.0]),
        ..Default::default()
    };
    let flattened = PageOverlay {
        page: 1,
        png_data: png(20, 30, [0, 0, 0, 255]),
        replace_page_content: true,
        ..Default::default()
    };
    // The order of the list must not matter for the redaction
    apply_overlays(
        &src,
        None,
        &first,
        vec![mark(png(3, 3, [255, 0, 0, 255])), flattened],
        Some("{}".into()),
    )
    .unwrap();
    apply_overlays(
        &first,
        None,
        &second,
        vec![mark(png(4, 4, [0, 255, 0, 255]))],
        Some("{}".into()),
    )
    .unwrap();

    let doc = Document::load(&second).unwrap();
    let mut widths: Vec<i64> = doc
        .objects
        .values()
        .filter_map(|o| o.as_stream().ok()?.dict.get(b"Width").ok()?.as_i64().ok())
        .collect();
    widths.sort();
    assert_eq!(
        widths,
        [4, 20],
        "flattened page and new mark, but not the old mark"
    );
    let content = page_content(&second, 1);
    assert_eq!(content.matches(" Do").count(), 2);

    let clean = read_editor_document(&second)
        .unwrap()
        .clean_pdf_bytes
        .unwrap();
    let clean = Document::load_mem(&clean).unwrap();
    let content = clean.get_page_content(clean.get_pages()[&1]);
    assert_eq!(String::from_utf8_lossy(&content).matches(" Do").count(), 1);
}

// --- Placement ---------------------------------------------------------------

#[test]
fn overlays_follow_rotation_and_crop_box() {
    // Displayed area: 200 x 300 pt at (30, 50) in user space
    let cases = [
        (
            0,
            "50.00 0 0 30.00 40.00 70.00 cm",
            "200.00 0 0 300.00 30.00 50.00 cm",
            "1.0000 0 0 1.0000",
        ),
        (
            90,
            "0 50.00 -30.00 0 210.00 60.00 cm",
            "0 300.00 -200.00 0 230.00 50.00 cm",
            "0 1.0000 -1.0000 0",
        ),
        (
            180,
            "-50.00 0 0 -30.00 220.00 330.00 cm",
            "-200.00 0 0 -300.00 230.00 350.00 cm",
            "-1.0000 0 0 -1.0000",
        ),
        (
            270,
            "0 -50.00 30.00 0 50.00 340.00 cm",
            "0 -300.00 200.00 0 30.00 350.00 cm",
            "0 -1.0000 1.0000 0",
        ),
        (
            -90,
            "0 -50.00 30.00 0 50.00 340.00 cm",
            "0 -300.00 200.00 0 30.00 350.00 cm",
            "0 -1.0000 1.0000 0",
        ),
    ];
    for (rotate, boxed, full, text_axes) in cases {
        let ws = workspace("rotate");
        let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
        let mut b = Builder::new();
        // Geometry is inherited, the CropBox sticks out of the MediaBox
        b.pages_node.set("Rotate", rotate);
        b.pages_node.set("CropBox", rect([30, 50, 900, 350]));
        b.page("0 0 9 9 re f", vec![("MediaBox", rect([10, 20, 230, 420]))]);
        b.finish(&src);

        let overlays = vec![
            PageOverlay {
                page: 1,
                png_data: png(5, 3, [0, 0, 255, 255]),
                bbox: Some([10.0, 20.0, 50.0, 30.0]),
                texts: vec![OverlayText {
                    text: "Aa".into(),
                    x: 10.0,
                    y: 10.0,
                    font_size: 10.0,
                    color: "#000000".into(),
                    opacity: 1.0,
                    line_height: None,
                }],
                ..Default::default()
            },
            PageOverlay {
                page: 1,
                png_data: png(5, 3, [0, 0, 255, 90]),
                ..Default::default()
            },
        ];
        apply_overlays(&src, None, &out, overlays, None).unwrap();
        let content = page_content(&out, 1);
        assert!(
            content.contains(boxed),
            "/Rotate {rotate}: expected {boxed} in\n{content}"
        );
        assert!(
            content.contains(full),
            "/Rotate {rotate}: expected {full} in\n{content}"
        );
        assert!(
            content.contains(text_axes),
            "/Rotate {rotate}: expected {text_axes} in\n{content}"
        );

        // A redacted page keeps its rotation, so the same transform applies
        redact(&src, &out, &[1]);
        assert!(page_content(&out, 1).contains(full));
    }
}

#[test]
fn overlays_ignore_graphics_state_left_by_the_page() {
    let ws = workspace("state");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    b.page("q 0.1 0 0 0.1 5 5 cm q", vec![]);
    b.page("q 0.1 0 0 0.1 5 5 cm Q", vec![]);
    b.finish(&src);
    let overlay = |page| PageOverlay {
        page,
        png_data: png(1, 1, [1, 2, 3, 255]),
        ..Default::default()
    };
    apply_overlays(
        &src,
        None,
        &out,
        vec![overlay(1), overlay(2)],
        Some("{}".into()),
    )
    .unwrap();

    let content = page_content(&out, 1);
    assert!(content.starts_with("q\n"));
    let before_overlay = &content[..content.find("200.00 0 0 300.00").unwrap()];
    let count = |op: &str| {
        before_overlay
            .split_whitespace()
            .filter(|token| *token == op)
            .count()
    };
    assert_eq!(
        count("q"),
        count("Q") + 1,
        "only the overlay's own q may be open:\n{content}"
    );
    assert!(
        page_content(&out, 2).starts_with("q 0.1"),
        "balanced content needs no guard"
    );

    // Everything added is removed again when the file is reopened
    let clean =
        Document::load_mem(&read_editor_document(&out).unwrap().clean_pdf_bytes.unwrap()).unwrap();
    let content = clean.get_page_content(clean.get_pages()[&1]);
    assert_eq!(
        String::from_utf8_lossy(&content).trim(),
        "q 0.1 0 0 0.1 5 5 cm q"
    );
}

#[test]
fn overlay_does_not_hide_inherited_resources() {
    let ws = workspace("inherited");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    let image = b.image("INHERITED-IMAGE");
    b.pages_node.set(
        "Resources",
        dict(vec![("XObject", dict(vec![("Im1", image)]).into())]),
    );
    b.page("/Im1 Do", vec![]);
    b.finish(&src);
    let overlay = PageOverlay {
        page: 1,
        png_data: png(1, 1, [1, 2, 3, 255]),
        ..Default::default()
    };
    apply_overlays(&src, None, &out, vec![overlay], None).unwrap();
    let doc = Document::load(&out).unwrap();
    assert!(page_resource(&doc, 1, "XObject", "Im1").is_some());
    assert!(page_resource(&doc, 1, "XObject", "ImOvl").is_some());
}

// --- Text --------------------------------------------------------------------

fn has_unicode_font(doc: &Document) -> bool {
    doc.objects
        .values()
        .any(|o| o.as_dict().is_ok_and(|d| d.has(b"FontFile2")))
}

#[test]
fn turkish_watermark_round_trip() {
    let ws = workspace("watermark");
    let (src, marked, out) = (
        ws.join("src.pdf"),
        ws.join("marked.pdf"),
        ws.join("out.pdf"),
    );
    let mut b = Builder::new();
    for _ in 0..3 {
        b.page("BT (body) Tj ET", vec![]);
    }
    b.finish(&src);
    run(add_watermark(
        text(&src),
        text(&marked),
        "GİZLİ ığşç".into(),
        30.0,
        0.3,
    ))
    .unwrap();

    let doc = Document::load(&marked).unwrap();
    if !has_unicode_font(&doc) {
        return; // no system font: covered by the Helvetica unit test
    }
    assert!(doc.extract_text(&[2]).unwrap().contains("GİZLİ ığşç"));
    let fonts = doc
        .objects
        .values()
        .filter(|o| o.as_dict().is_ok_and(|d| d.has(b"FontFile2")))
        .count();
    assert_eq!(fonts, 1, "the font is embedded once for all pages");
    assert!(
        std::fs::metadata(&marked).unwrap().len() < 40_000,
        "only a subset is embedded"
    );
    let content = page_content(&marked, 1);
    assert!(content.contains("/Artifact <</Type /Pagination /Subtype /Watermark>> BDC"));
    assert!(content.contains("EMC"));

    for target in [None, Some("GİZLİ"), Some("gizli"), Some("GİZLİ ığşç")] {
        remove_watermark_doc(&marked, &out, target, None).unwrap();
        for page in 1..=3 {
            assert_eq!(
                page_content(&out, page).trim(),
                "BT (body) Tj ET",
                "target {target:?}"
            );
        }
        let doc = Document::load(&out).unwrap();
        assert!(
            !has_unicode_font(&doc),
            "the watermark font must be removed too"
        );
    }

    // A zone filter that excludes the center leaves the watermark alone
    let edges = WatermarkZones {
        top: true,
        center: false,
        bottom: true,
    };
    remove_watermark_doc(&marked, &out, Some("GİZLİ"), Some(&edges)).unwrap();
    assert!(Document::load(&out)
        .unwrap()
        .extract_text(&[1])
        .unwrap()
        .contains("GİZLİ"));
}

fn overlay_text(content: &str, y: f64) -> OverlayText {
    OverlayText {
        text: content.into(),
        x: 20.0,
        y,
        font_size: 20.0,
        color: "#ff8000".into(),
        opacity: 0.5,
        line_height: Some(1.5),
    }
}

#[test]
fn overlay_texts_are_real_text_and_editable_again() {
    let ws = workspace("texts");
    let (src, out, again) = (ws.join("src.pdf"), ws.join("out.pdf"), ws.join("again.pdf"));
    let mut b = Builder::new();
    b.page("BT (body) Tj ET", vec![]);
    b.finish(&src);

    // Exactly what the frontend sends; png_data may be empty or missing
    let json = r##"[{"page":1,"png_data":[],"replace_page_content":false,"bbox":null,
        "texts":[{"text":"İğne\nşöför ÇAĞ","x":20,"y":30,"font_size":20,"color":"#ff8000","opacity":0.5,"line_height":1.5}]},
        {"page":1,"texts":[{"text":"ek","x":1,"y":2,"font_size":8}]}]"##;
    let overlays: Vec<PageOverlay> = serde_json::from_str(json).unwrap();
    apply_overlays(&src, None, &out, overlays, Some("{}".into())).unwrap();

    let doc = Document::load(&out).unwrap();
    if !has_unicode_font(&doc) {
        return;
    }
    let shown = doc.extract_text(&[1]).unwrap();
    for line in ["İğne", "şöför ÇAĞ", "ek"] {
        assert!(shown.contains(line), "{line} missing in {shown:?}");
    }
    let content = page_content(&out, 1);
    assert!(content.contains("1.000 0.502 0.000 rg"));
    // Baselines: y down from the top edge, one ascent below it, 1.5 em apart
    let baselines: Vec<f64> = content
        .lines()
        .filter(|line| line.ends_with(" Tm") && line.contains(" 20.00 "))
        .map(|line| line.split(' ').nth(5).unwrap().parse().unwrap())
        .collect();
    assert_eq!(baselines.len(), 2);
    assert!((baselines[0] - baselines[1] - 30.0).abs() < 0.02);
    assert!((250.0..258.0).contains(&baselines[0]), "{baselines:?}");

    // Saving again replaces the overlay instead of stacking a second one
    let next = PageOverlay {
        page: 1,
        texts: vec![overlay_text("yeni", 5.0)],
        ..Default::default()
    };
    apply_overlays(&out, None, &again, vec![next], Some("{}".into())).unwrap();
    let shown = Document::load(&again).unwrap().extract_text(&[1]).unwrap();
    assert!(shown.contains("yeni") && !shown.contains("ek") && !shown.contains("İğne"));

    let clean = Document::load_mem(
        &read_editor_document(&again)
            .unwrap()
            .clean_pdf_bytes
            .unwrap(),
    )
    .unwrap();
    assert!(!has_unicode_font(&clean));
    let content = clean.get_page_content(clean.get_pages()[&1]);
    assert_eq!(String::from_utf8_lossy(&content).trim(), "BT (body) Tj ET");
}

#[test]
fn explicit_watermark_target_is_found_in_glyph_encoded_text() {
    let ws = workspace("target");
    let (src, out, cleaned) = (
        ws.join("src.pdf"),
        ws.join("out.pdf"),
        ws.join("cleaned.pdf"),
    );
    let mut b = Builder::new();
    b.page("BT (body) Tj ET", vec![]);
    b.finish(&src);
    let texts = vec![
        overlay_text("GİZLİ", 100.0),
        overlay_text("www.kalsın.com", 150.0),
        // Lowercase body text is not what an upper case target asks for
        overlay_text("gizlilik ilkeleri", 200.0),
    ];
    let overlay = PageOverlay {
        page: 1,
        texts,
        ..Default::default()
    };
    apply_overlays(&src, None, &out, vec![overlay], None).unwrap();
    if !has_unicode_font(&Document::load(&out).unwrap()) {
        return;
    }

    remove_watermark_doc(&out, &cleaned, Some("GİZLİ"), None).unwrap();
    let shown = Document::load(&cleaned)
        .unwrap()
        .extract_text(&[1])
        .unwrap();
    assert!(!shown.contains("GİZLİ"), "{shown:?}");
    assert!(
        shown.contains("www.kalsın.com") && shown.contains("gizlilik ilkeleri"),
        "{shown:?}"
    );

    // Automatic cleaning must not start judging ordinary embedded-font text
    remove_watermark_doc(&out, &cleaned, None, None).unwrap();
    let shown = Document::load(&cleaned)
        .unwrap()
        .extract_text(&[1])
        .unwrap();
    assert!(
        shown.contains("GİZLİ") && shown.contains("www.kalsın.com"),
        "{shown:?}"
    );
}

#[test]
fn watermark_removal_keeps_blocks_that_only_set_the_font() {
    let ws = workspace("font_state");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    // reportlab writes pages like this
    b.page(
        "BT /F1 10 Tf 12 TL ET\nBT 1 0 0 1 50 200 Tm (body) Tj ET",
        vec![],
    );
    b.finish(&src);
    run(add_watermark(
        text(&src),
        text(&src),
        "GİZLİ".into(),
        30.0,
        0.3,
    ))
    .unwrap();
    remove_watermark_doc(&src, &out, None, None).unwrap();
    let content = page_content(&out, 1);
    assert!(
        content.contains("/F1 10 Tf") && content.contains("(body) Tj"),
        "{content}"
    );
}

#[test]
fn page_numbers_share_one_helvetica_font() {
    let ws = workspace("helvetica");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let mut b = Builder::new();
    for _ in 0..4 {
        b.page("BT (body) Tj ET", vec![]);
    }
    b.finish(&src);
    run(add_page_numbers(text(&src), text(&out), 10.0, 20.0)).unwrap();
    run(add_page_numbers(text(&out), text(&out), 10.0, 20.0)).unwrap();
    let doc = Document::load(&out).unwrap();
    let fonts = doc
        .objects
        .values()
        .filter(|o| o.as_dict().is_ok_and(|d| d.has(b"BaseFont")))
        .count();
    assert_eq!(fonts, 1);
    assert!(page_resource(&doc, 4, "Font", "PK_Font").is_some());
}
