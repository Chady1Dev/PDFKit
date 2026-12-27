//! What the editor relies on when it saves: annotations that follow their page,
//! files that survive a failed save, form values and protected documents.

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use pdfkit_lib::commands::annotate::{
    apply_overlays, read_editor_document, read_protected_document, replace_file, sync_editor_data, OverlayText,
    PageOverlay,
};
use pdfkit_lib::commands::forms::{fill_form_frame, list_form_fields};
use pdfkit_lib::commands::security::encrypt_pdf;
use pdfkit_lib::ipc::{build_frame, Frame};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn workspace(name: &str) -> PathBuf {
    let number = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("pdfkit_editor_{name}_{}_{number}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::block_on(future)
}

/// Pages of 200 x 300 points. `edit` may add to the catalog and to the pages.
fn write_pdf(path: &Path, pages: usize, edit: impl FnOnce(&mut Document, &mut Dictionary, &[ObjectId])) {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let ids: Vec<ObjectId> = (1..=pages)
        .map(|n| {
            let content = doc.add_object(Stream::new(dictionary! {}, format!("% page {n}").into_bytes()));
            doc.add_object(dictionary! {
                "Type" => "Page",
                "Parent" => pages_id,
                "MediaBox" => vec![0.into(), 0.into(), 200.into(), 300.into()],
                "Contents" => content,
            })
        })
        .collect();
    let kids: Vec<Object> = ids.iter().map(|id| Object::Reference(*id)).collect();
    doc.set_object(pages_id, dictionary! { "Type" => "Pages", "Count" => pages as i64, "Kids" => kids });
    let mut catalog = dictionary! { "Type" => "Catalog", "Pages" => pages_id };
    edit(&mut doc, &mut catalog, &ids);
    let catalog = doc.add_object(catalog);
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

/// A document with one text annotation on each page, as the editor saves it.
fn annotated(path: &Path, pages: usize) {
    let plain = path.with_extension("plain.pdf");
    write_pdf(&plain, pages, |_, _, _| {});
    let overlays = (1..=pages as u32)
        .map(|page| PageOverlay {
            page,
            texts: vec![OverlayText {
                text: format!("NOTE{page}"),
                x: 10.0,
                y: 10.0,
                font_size: 12.0,
                color: "#ff0000".into(),
                opacity: 1.0,
                line_height: None,
            }],
            ..Default::default()
        })
        .collect();
    let data: serde_json::Map<_, _> =
        (1..=pages).map(|n| (n.to_string(), serde_json::json!([{ "text": format!("NOTE{n}") }]))).collect();
    apply_overlays(&plain, None, path, overlays, Some(serde_json::Value::Object(data).to_string())).unwrap();
}

/// The annotation text of each page that the editor would show.
fn notes(json: Option<String>) -> Vec<(String, String)> {
    let data: serde_json::Map<String, serde_json::Value> = serde_json::from_str(&json.unwrap()).unwrap();
    data.into_iter().map(|(page, items)| (page, items[0]["text"].as_str().unwrap().to_string())).collect()
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

/// Applies a change like the page tools do, without telling the editor data.
fn change_pages(path: &Path, change: impl FnOnce(&mut Document, &mut Vec<Object>)) {
    let mut doc = Document::load(path).unwrap();
    let pages_id = doc.catalog().unwrap().get(b"Pages").unwrap().as_reference().unwrap();
    let mut kids = doc.get_dictionary(pages_id).unwrap().get(b"Kids").unwrap().as_array().unwrap().clone();
    change(&mut doc, &mut kids);
    let pages = doc.get_dictionary_mut(pages_id).unwrap();
    pages.set("Count", kids.len() as i64);
    pages.set("Kids", kids);
    doc.save(path).unwrap();
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack.windows(needle.len()).any(|part| part == needle.as_bytes())
}

#[test]
fn annotations_follow_moved_pages() {
    let path = workspace("moved").join("doc.pdf");
    annotated(&path, 3);
    change_pages(&path, |_, kids| kids.rotate_left(1));

    let opened = read_editor_document(&path).unwrap();
    assert_eq!(notes(opened.annotations_json), pairs(&[("1", "NOTE2"), ("2", "NOTE3"), ("3", "NOTE1")]));
}

#[test]
fn annotations_of_removed_pages_leave_the_file() {
    let path = workspace("removed").join("doc.pdf");
    annotated(&path, 3);
    change_pages(&path, |_, kids| {
        kids.remove(1);
    });

    let mut doc = Document::load(&path).unwrap();
    sync_editor_data(&mut doc);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    assert!(!contains(&bytes, "NOTE2"), "the text of the removed page is still in the file");

    let opened = read_editor_document(&path).unwrap();
    assert_eq!(notes(opened.annotations_json), pairs(&[("1", "NOTE1"), ("2", "NOTE3")]));
}

#[test]
fn annotations_on_a_turned_page_become_permanent() {
    let path = workspace("turned").join("doc.pdf");
    annotated(&path, 2);
    change_pages(&path, |doc, kids| {
        let first = kids[0].as_reference().unwrap();
        doc.get_dictionary_mut(first).unwrap().set("Rotate", 90);
    });

    let opened = read_editor_document(&path).unwrap();
    assert_eq!(notes(opened.annotations_json), pairs(&[("2", "NOTE2")]));
    // The annotation of the turned page is still drawn, the other one is taken out for editing.
    let doc = Document::load_mem(&opened.clean_pdf_bytes.unwrap()).unwrap();
    let has_font = |page: u32| {
        let (resources, _) = doc.get_page_resources(doc.get_pages()[&page]).unwrap();
        resources.unwrap().get(b"Font").and_then(Object::as_dict).is_ok_and(|fonts| !fonts.is_empty())
    };
    assert!(has_font(1));
    assert!(!has_font(2));
}

#[test]
fn annotations_of_the_last_save_leave_the_file() {
    let dir = workspace("replaced");
    let (path, next) = (dir.join("doc.pdf"), dir.join("next.pdf"));
    annotated(&path, 1);
    apply_overlays(&path, None, &next, Vec::new(), Some("{}".into())).unwrap();

    // Every object counts, also those that nothing refers to any more.
    let doc = Document::load(&next).unwrap();
    for (id, object) in &doc.objects {
        if let Ok(stream) = object.as_stream() {
            let data = stream.decompressed_content().unwrap_or_else(|_| stream.content.clone());
            assert!(!contains(&data, "NOTE1"), "object {id:?} still holds the old annotation");
        }
    }
}

#[test]
fn a_failed_save_keeps_the_old_file() {
    let dir = workspace("failed");
    let path = dir.join("doc.pdf");
    std::fs::write(&path, b"old").unwrap();

    let failed = replace_file(&path, |file| {
        file.write_all(b"half")?;
        Err(std::io::Error::other("stop").into())
    });
    assert!(failed.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "a temporary file is left over");

    replace_file(&path, |file| Ok(file.write_all(b"new")?)).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
}

#[test]
fn a_read_only_file_is_not_replaced() {
    let path = workspace("readonly").join("doc.pdf");
    std::fs::write(&path, b"old").unwrap();
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone()).unwrap();

    let error = replace_file(&path, |file| Ok(file.write_all(b"new")?)).unwrap_err().to_string();
    assert!(error.contains("salt okunur olduğu"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), b"old");

    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
}

#[cfg(windows)]
#[test]
fn a_locked_file_is_reported_and_kept() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = workspace("locked");
    let path = dir.join("doc.pdf");
    std::fs::write(&path, b"old").unwrap();

    // Others may read, as most viewers and Office allow it.
    let holder = std::fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
    let error = replace_file(&path, |file| Ok(file.write_all(b"new")?)).unwrap_err().to_string();
    assert!(error.contains("başka bir programda açık (!). Lütfen"), "{error}");
    drop(holder);
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn a_protected_document_keeps_its_annotations_editable() {
    let dir = workspace("protected");
    let (path, locked) = (dir.join("doc.pdf"), dir.join("locked.pdf"));
    annotated(&path, 2);
    run(encrypt_pdf(text(&path), text(&locked), "test1234".into(), String::new(), None, None)).unwrap();

    assert!(read_editor_document(&locked).is_err());
    assert!(read_protected_document(&locked, "wrong").is_err());
    let opened = read_protected_document(&locked, "test1234").unwrap();
    assert_eq!(notes(opened.annotations_json), pairs(&[("1", "NOTE1"), ("2", "NOTE2")]));
    let doc = Document::load_mem(&opened.clean_pdf_bytes.unwrap()).unwrap();
    assert!(!doc.is_encrypted());
    assert!(!doc.catalog().unwrap().has(b"PDFKit_OverlayStreams"));
}

#[test]
fn a_restricted_document_can_be_saved() {
    let dir = workspace("restricted");
    let (plain, locked, saved) = (dir.join("doc.pdf"), dir.join("locked.pdf"), dir.join("saved.pdf"));
    write_pdf(&plain, 2, |_, _, _| {});
    run(encrypt_pdf(text(&plain), text(&locked), String::new(), "owner".into(), None, None)).unwrap();

    assert!(Document::load(&locked).unwrap().was_encrypted());
    let result = apply_overlays(&locked, None, &saved, Vec::new(), Some("{}".into())).unwrap();
    assert_eq!(result.total_pages, 2);
    assert!(!Document::load(&saved).unwrap().was_encrypted());
}

/// Two people with the same field names below them, inherited types, a field
/// shown in two places, a list that stores codes, and a radio group.
fn write_form(path: &Path) {
    write_pdf(path, 1, |doc, catalog, pages| {
        let page = pages[0];
        let rect = |y: i64| Object::Array(vec![10.into(), y.into(), 110.into(), (y + 20).into()]);
        let mut fields = Vec::new();
        let mut widgets = Vec::new();

        for (index, person) in ["buyer", "seller"].into_iter().enumerate() {
            let parent = doc.new_object_id();
            let kid = doc.add_object(dictionary! {
                "Subtype" => "Widget", "T" => Object::string_literal("name"), "Parent" => parent,
                "Rect" => rect(250 - 30 * index as i64), "P" => page,
            });
            doc.set_object(parent, dictionary! {
                "T" => Object::string_literal(person), "FT" => "Tx", "Kids" => vec![kid.into()],
                "DA" => Object::string_literal("/Helv 12 Tf 0 g"),
            });
            fields.push(parent.into());
            widgets.push(kid.into());
        }

        let twice = doc.new_object_id();
        let places: Vec<Object> = [180, 150]
            .map(|y| {
                doc.add_object(dictionary! { "Subtype" => "Widget", "Parent" => twice, "Rect" => rect(y), "P" => page })
                    .into()
            })
            .to_vec();
        widgets.extend(places.clone());
        doc.set_object(twice, dictionary! {
            "T" => Object::string_literal("twice"), "FT" => "Tx", "V" => Object::string_literal("old"), "Kids" => places,
        });
        fields.push(twice.into());

        let option = |code: &str, label: &str| {
            Object::Array(vec![Object::string_literal(code), Object::string_literal(label)])
        };
        let list = doc.add_object(dictionary! {
            "Subtype" => "Widget", "T" => Object::string_literal("city"), "FT" => "Ch", "Ff" => 1 << 17,
            "V" => Object::string_literal("06"), "Rect" => rect(120), "P" => page,
            "Opt" => vec![option("06", "Ankara"), option("34", "Istanbul")],
        });
        fields.push(list.into());
        widgets.push(list.into());

        let group = doc.new_object_id();
        let buttons: Vec<Object> = ["0", "1"]
            .into_iter()
            .map(|state| {
                let picture = doc.add_object(Stream::new(dictionary! { "Subtype" => "Form" }, Vec::new()));
                let states = Dictionary::from_iter([(state, Object::Reference(picture))]);
                doc.add_object(dictionary! {
                    "Subtype" => "Widget", "Parent" => group, "Rect" => rect(80), "P" => page, "AS" => "Off",
                    "AP" => dictionary! { "N" => states },
                })
                .into()
            })
            .collect();
        widgets.extend(buttons.clone());
        doc.set_object(group, dictionary! {
            "T" => Object::string_literal("answer"), "FT" => "Btn", "Ff" => 1 << 15, "Kids" => buttons,
        });
        fields.push(group.into());

        doc.get_dictionary_mut(page).unwrap().set("Annots", widgets);
        catalog.set("AcroForm", dictionary! { "Fields" => fields });
    });
}

fn fill(input: &Path, values: serde_json::Value, document: Option<&[u8]>) -> Document {
    let meta = serde_json::json!({ "input": text(input), "values": values });
    let blobs: Vec<&[u8]> = document.into_iter().collect();
    let frame = Frame::parse(build_frame(&meta, &blobs).unwrap()).unwrap();
    Document::load_mem(&fill_form_frame(&frame).unwrap()).unwrap()
}

fn values_of(doc: &mut Document, dir: &Path) -> Vec<(String, String)> {
    let path = dir.join("filled.pdf");
    doc.save(&path).unwrap();
    run(list_form_fields(text(&path))).unwrap().into_iter().map(|field| (field.name, field.value)).collect()
}

#[test]
fn nested_and_repeated_fields_are_filled() {
    let dir = workspace("form");
    let path = dir.join("form.pdf");
    write_form(&path);
    let before = std::fs::read(&path).unwrap();

    let mut doc = fill(
        &path,
        serde_json::json!({ "seller.name": "Işık Çağ", "twice": "new", "city": "Istanbul", "answer": "0" }),
        None,
    );
    assert_eq!(
        values_of(&mut doc, &dir),
        pairs(&[
            ("buyer.name", ""),
            ("seller.name", "Işık Çağ"),
            ("twice", "new"),
            ("city", "Istanbul"),
            ("answer", "0"),
        ])
    );
    assert_eq!(std::fs::read(&path).unwrap(), before, "the original was touched");

    let page = doc.get_pages()[&1];
    let widgets: Vec<&Dictionary> = doc.get_page_annotations(page).unwrap();
    let is_drawn = |index: usize| widgets[index].has(b"AP");
    assert!(!is_drawn(0), "an empty field got a picture");
    assert!(is_drawn(1) && is_drawn(2) && is_drawn(3), "a filled field is not drawn everywhere");
    let state = |index: usize| widgets[index].get(b"AS").unwrap().as_name().unwrap();
    assert_eq!([state(5), state(6)], [b"0".as_slice(), b"Off"]);
    // The list stores the code of the city, not the text shown.
    assert_eq!(widgets[4].get(b"V").unwrap().as_str().unwrap(), b"34");
}

#[test]
fn values_without_a_picture_get_one() {
    let dir = workspace("picture");
    let path = dir.join("form.pdf");
    write_form(&path);

    let doc = fill(&path, serde_json::json!({ "buyer.name": "x" }), None);
    let widgets = doc.get_page_annotations(doc.get_pages()[&1]).unwrap();
    assert!(widgets[2].has(b"AP") && widgets[3].has(b"AP"));
}

#[test]
fn a_document_in_memory_replaces_the_file() {
    let dir = workspace("memory");
    let path = dir.join("form.pdf");
    write_form(&path);
    let bytes = std::fs::read(&path).unwrap();

    let mut doc = fill(&dir.join("missing.pdf"), serde_json::json!({ "twice": "new" }), Some(&bytes));
    assert!(values_of(&mut doc, &dir).contains(&("twice".into(), "new".into())));
}

#[test]
fn an_untouched_form_is_drawn_too() {
    // Redacting a page needs a picture of every value, even if the user changed none.
    let dir = workspace("untouched");
    let path = dir.join("form.pdf");
    write_form(&path);

    let mut doc = fill(&path, serde_json::json!({}), None);
    let widgets = doc.get_page_annotations(doc.get_pages()[&1]).unwrap();
    assert!(widgets[2].has(b"AP") && widgets[3].has(b"AP"));
    let mut original = Document::load(&path).unwrap();
    assert_eq!(values_of(&mut doc, &dir), values_of(&mut original, &dir));
}

#[test]
fn a_missing_folder_is_reported() {
    let dir = workspace("missing-folder");
    let error = pdfkit_lib::commands::annotate::replace_file(&dir.join("gone").join("x.pdf"), |_| Ok(())).unwrap_err();
    assert!(error.to_string().contains("Klasör bulunamadı"), "{error}");
}

#[test]
fn empty_and_outdated_pictures_are_replaced() {
    let dir = workspace("outdated");
    let path = dir.join("form.pdf");
    write_form(&path);
    let picture = |doc: &Document, index: usize| {
        let ap = doc.get_page_annotations(doc.get_pages()[&1]).unwrap()[index].get(b"AP").unwrap().clone();
        ap.as_dict().unwrap().get(b"N").unwrap().as_reference().unwrap()
    };

    // First without a picture, written as null.
    let mut doc = Document::load(&path).unwrap();
    let page = doc.get_pages()[&1];
    let ids: Vec<ObjectId> = doc
        .get_dictionary(page)
        .unwrap()
        .get(b"Annots")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o.as_reference().unwrap())
        .collect();
    doc.get_dictionary_mut(ids[2]).unwrap().set("AP", Object::Null);
    doc.save(&path).unwrap();
    let mut drawn = fill(&path, serde_json::json!({}), None);
    let first = picture(&drawn, 2);

    // A current picture stays, an outdated one is drawn again.
    drawn.save(&path).unwrap();
    let mut kept = fill(&path, serde_json::json!({}), None);
    assert_eq!(picture(&kept, 2), first);
    let form = kept.catalog().unwrap().get(b"AcroForm").unwrap().clone();
    let form = match &form {
        Object::Reference(id) => kept.get_dictionary_mut(*id).unwrap(),
        _ => kept.catalog_mut().unwrap().get_mut(b"AcroForm").unwrap().as_dict_mut().unwrap(),
    };
    form.set("NeedAppearances", true);
    kept.save(&path).unwrap();
    assert_ne!(picture(&fill(&path, serde_json::json!({}), None), 2), first);
}
