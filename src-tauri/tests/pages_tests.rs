//! Merging, splitting and organising pages, damaged and protected input files,
//! hidden data, and pictures turned into PDF pages.

use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use pdfkit_lib::commands;
use pdfkit_lib::commands::organize::OrganizePage;
use pdfkit_lib::commands::split::PageRange;
use std::path::{Path, PathBuf};

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pdfkit_pages_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::block_on(future)
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A document with one bookmark, one text field `ad` and one line of text per
/// page. The page size and rotation are only set on the page tree.
fn document(label: &str, pages: usize) -> Document {
    let mut doc = Document::with_version("1.7");
    let pages_id = doc.new_object_id();
    let outline_id = doc.new_object_id();
    let font = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let (mut kids, mut bookmarks): (Vec<Object>, Vec<ObjectId>) = Default::default();
    let mut fields: Vec<Object> = Vec::new();
    for number in 1..=pages {
        let content = format!("BT /F1 12 Tf 20 20 Td ({label}{number}) Tj ET");
        let content = doc.add_object(Stream::new(dictionary! {}, content.into_bytes()));
        let field = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
            "T" => Object::string_literal(format!("ad{number}")),
            "V" => Object::string_literal(format!("deger-{label}{number}")),
            "Rect" => vec![10.into(), 50.into(), 90.into(), 70.into()],
        });
        let page = doc.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content, "Annots" => vec![field.into()],
            // Not inherited: `extract_text` of lopdf would not find it.
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        });
        kids.push(page.into());
        fields.push(field.into());
        bookmarks.push(doc.add_object(dictionary! {
            "Title" => Object::string_literal(format!("Bolum {label}{number}")),
            "Parent" => outline_id, "Dest" => vec![page.into(), "Fit".into()],
        }));
    }
    for pair in bookmarks.windows(2) {
        doc.get_dictionary_mut(pair[0]).unwrap().set("Next", pair[1]);
        doc.get_dictionary_mut(pair[1]).unwrap().set("Prev", pair[0]);
    }
    let outline = dictionary! {
        "Type" => "Outlines", "First" => bookmarks[0], "Last" => bookmarks[pages - 1], "Count" => pages as i64,
    };
    doc.objects.insert(outline_id, outline.into());
    let tree = dictionary! {
        "Type" => "Pages", "Kids" => kids, "Count" => pages as i64, "Rotate" => 90,
        "MediaBox" => vec![0.into(), 0.into(), 200.into(), 300.into()],
    };
    doc.objects.insert(pages_id, tree.into());
    let catalog = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages_id, "Outlines" => outline_id,
        "AcroForm" => dictionary! { "Fields" => fields },
    });
    doc.trailer.set("Root", catalog);
    doc
}

fn save(ws: &Path, name: &str, mut doc: Document) -> PathBuf {
    let path = ws.join(name);
    doc.save(&path).unwrap();
    path
}

/// The whole file with its streams decompressed, to look for leftovers.
fn raw(path: &Path) -> String {
    let mut doc = Document::load(path).unwrap();
    doc.decompress();
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn bookmark_titles(doc: &Document) -> Vec<String> {
    let mut titles = Vec::new();
    let outline = doc.catalog().unwrap().get(b"Outlines").and_then(Object::as_reference);
    let mut next = outline.and_then(|id| doc.get_dictionary(id)?.get(b"First")?.as_reference());
    while let Ok(id) = next {
        let item = doc.get_dictionary(id).unwrap();
        titles.push(String::from_utf8_lossy(item.get(b"Title").unwrap().as_str().unwrap()).into_owned());
        next = item.get(b"Next").and_then(Object::as_reference);
    }
    titles
}

fn field_names(doc: &Document) -> Vec<String> {
    let form = doc.catalog().unwrap().get(b"AcroForm").unwrap();
    let form = doc.dereference(form).unwrap().1.as_dict().unwrap();
    let fields = doc.dereference(form.get(b"Fields").unwrap()).unwrap().1.as_array().unwrap();
    fields
        .iter()
        .map(|field| {
            let field = doc.dereference(field).unwrap().1.as_dict().unwrap();
            String::from_utf8_lossy(field.get(b"T").unwrap().as_str().unwrap()).into_owned()
        })
        .collect()
}

#[test]
fn merging_keeps_bookmarks_and_form_fields() {
    let ws = workspace("merge");
    let inputs = [save(&ws, "a.pdf", document("A", 2)), save(&ws, "b.pdf", document("B", 1))];
    let out = ws.join("out.pdf");
    run(commands::merge::merge_pdfs(inputs.iter().map(|path| text(path)).collect(), text(&out))).unwrap();

    let doc = Document::load(&out).unwrap();
    assert_eq!(doc.get_pages().len(), 3);
    assert_eq!(doc.extract_text(&[3]).unwrap().trim(), "B1");
    assert_eq!(bookmark_titles(&doc), ["Bolum A1", "Bolum A2", "Bolum B1"]);
    // Two fields with one name would be the same field and share their value.
    let names = field_names(&doc);
    assert_eq!(names.len(), 3);
    assert_eq!(&names[..2], ["ad1", "ad2"]);
    assert!(names[2].starts_with("ad1") && names[2] != "ad1", "{names:?}");
}

/// Sharing three pages of a contract must not hand over the rest of it.
#[test]
fn removed_pages_leave_nothing_behind() {
    let ws = workspace("remove");
    let source = save(&ws, "source.pdf", document("GIZLI", 4));

    let folder = ws.join("parts");
    std::fs::create_dir_all(&folder).unwrap();
    let ranges = vec![PageRange { start: 2, end: 2 }];
    let result = run(commands::split::split_pdf(text(&source), ranges, text(&folder))).unwrap();
    let part = PathBuf::from(&result.outputs[0]);

    let organized = ws.join("organized.pdf");
    let order = vec![OrganizePage { source_page: 2, rotate_delta: 0 }];
    run(commands::organize::organize_pdf(text(&source), order, text(&organized))).unwrap();

    for path in [part, organized] {
        let content = raw(&path);
        assert!(content.contains("GIZLI2"));
        for hidden in ["GIZLI1", "GIZLI3", "GIZLI4"] {
            assert!(!content.contains(hidden), "{hidden} in {path:?}");
        }
        let doc = Document::load(&path).unwrap();
        assert_eq!(bookmark_titles(&doc), ["Bolum GIZLI2"]);
        assert_eq!(field_names(&doc), ["ad2"]);
    }
}

#[test]
fn organizing_keeps_inherited_rotation_and_size() {
    let ws = workspace("inherited");
    let source = save(&ws, "source.pdf", document("S", 3));
    let out = ws.join("out.pdf");
    let order = [(3, 0), (1, 90)].map(|(source_page, rotate_delta)| OrganizePage { source_page, rotate_delta });
    run(commands::organize::organize_pdf(text(&source), order.into(), text(&out))).unwrap();

    let doc = Document::load(&out).unwrap();
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 2);
    for (number, label, rotation) in [(1, "S3", 90), (2, "S1", 180)] {
        assert_eq!(doc.extract_text(&[number]).unwrap().trim(), label);
        let page = doc.get_dictionary(pages[&number]).unwrap();
        assert_eq!(page.get(b"Rotate").unwrap().as_i64().unwrap(), rotation);
        assert_eq!(page.get(b"MediaBox").unwrap().as_array().unwrap().len(), 4);
    }
}

/// "Save the selected pages as a new PDF": some pages, in the order they were
/// selected, each with its own rotation; the source file stays as it is.
#[test]
fn selected_pages_in_order_with_their_rotation() {
    let ws = workspace("selected");
    let source = save(&ws, "source.pdf", document("S", 6));
    let before = std::fs::read(&source).unwrap();
    let out = ws.join("out.pdf");
    let order = [(5, 270), (2, 0), (4, 90)];
    let pages = order.map(|(source_page, rotate_delta)| OrganizePage { source_page, rotate_delta });
    let result = run(commands::organize::organize_pdf(text(&source), pages.into(), text(&out))).unwrap();
    assert_eq!(result.total_pages, 3);
    assert_eq!(std::fs::read(&source).unwrap(), before);

    let doc = Document::load(&out).unwrap();
    let pages = doc.get_pages();
    assert_eq!(pages.len(), 3);
    // The pages inherit a rotation of 90 degrees.
    for (number, label, rotation) in [(1, "S5", 0), (2, "S2", 90), (3, "S4", 180)] {
        assert_eq!(doc.extract_text(&[number]).unwrap().trim(), label);
        let page = doc.get_dictionary(pages[&number]).unwrap();
        let found = page.get(b"Rotate").and_then(Object::as_i64).unwrap_or(0);
        assert_eq!(found, rotation, "page {label}");
    }

    // Selecting nothing, or a protected file, is an error and writes no file.
    let none = ws.join("none.pdf");
    assert!(run(commands::organize::organize_pdf(text(&source), vec![], text(&none))).is_err());
    let locked = with_inline_encryption(&ws, "u", "o");
    let first = vec![OrganizePage { source_page: 1, rotate_delta: 0 }];
    assert!(run(commands::organize::organize_pdf(text(&locked), first, text(&none))).is_err());
    assert!(!none.exists());
}

/// Encrypts a document, then moves the encryption dictionary into the trailer
/// as MuPDF writes it.
fn with_inline_encryption(ws: &Path, user: &str, owner: &str) -> PathBuf {
    let source = save(ws, "plain.pdf", document("P", 2));
    let encrypted = ws.join("encrypted.pdf");
    run(commands::security::encrypt_pdf(
        text(&source),
        text(&encrypted),
        user.into(),
        owner.into(),
        None,
        Some("aes128".into()),
    ))
    .unwrap();

    let bytes = std::fs::read(&encrypted).unwrap();
    let find = |needle: &[u8], from: usize| {
        from + bytes[from..].windows(needle.len()).position(|window| window == needle).unwrap()
    };
    let reference = find(b"/Encrypt ", 0) + b"/Encrypt ".len();
    let digits = bytes[reference..].iter().take_while(|byte| byte.is_ascii_digit()).count();
    let id = std::str::from_utf8(&bytes[reference..reference + digits]).unwrap();
    let object = find(format!("\n{id} 0 obj").as_bytes(), 0);
    let dictionary = &bytes[find(b"<<", object)..find(b"endobj", object)];
    let mut inline = bytes[..reference].to_vec();
    inline.extend(dictionary);
    inline.extend(&bytes[find(b" R", reference) + 2..]);
    let path = ws.join("inline.pdf");
    std::fs::write(&path, inline).unwrap();
    path
}

/// These files seemed to be valid but empty: compressing one "succeeded" with
/// a file that had lost all of its pages.
#[test]
fn encryption_dictionary_inside_the_trailer() {
    let ws = workspace("inline_owner");
    let out = ws.join("out.pdf");
    let restricted = with_inline_encryption(&ws, "", "sahip");
    run(commands::compress::compress_pdf(text(&restricted), text(&out), None)).unwrap();
    let doc = Document::load(&out).unwrap();
    assert_eq!(doc.extract_text(&[1, 2]).unwrap().split_whitespace().collect::<Vec<_>>(), ["P1", "P2"]);

    let ws = workspace("inline_user");
    let out = ws.join("out.pdf");
    let locked = with_inline_encryption(&ws, "gizli", "sahip");
    let error = run(commands::compress::compress_pdf(text(&locked), text(&out), None)).unwrap_err();
    assert_eq!(error.to_string(), "Belge parola korumalı.");
    assert!(!out.exists());
    let decrypt = |password: &str| run(commands::security::decrypt_pdf(text(&locked), text(&out), password.into()));
    assert_eq!(decrypt("yanlis").unwrap_err().to_string(), "Parola yanlış.");
    decrypt("gizli").unwrap();
    assert_eq!(Document::load(&out).unwrap().get_pages().len(), 2);
}

#[test]
fn damaged_files_are_repaired_or_refused() {
    let ws = workspace("damaged");
    let source = save(&ws, "source.pdf", document("D", 2));
    let bytes = std::fs::read(&source).unwrap();
    let xref = bytes.windows(4).rposition(|window| window == b"xref").unwrap();
    let out = ws.join("out.pdf");
    let rotate = |name: &str, content: &[u8]| {
        let path = ws.join(name);
        std::fs::write(&path, content).unwrap();
        run(commands::rotate::rotate_pages(text(&path), vec![1], 90, text(&out)))
    };

    // No cross-reference table, as after an interrupted download.
    rotate("cut.pdf", &bytes[..xref]).unwrap();
    let doc = Document::load(&out).unwrap();
    assert_eq!(doc.get_pages().len(), 2);
    assert_eq!(doc.extract_text(&[2]).unwrap().trim(), "D2");

    for (name, content) in [("empty.pdf", &b""[..]), ("other.pdf", b"PK\x03\x04 not a PDF"), ("half.pdf", &bytes[..60])] {
        let error = rotate(name, content).unwrap_err();
        assert_eq!(error.to_string(), "Dosya bozuk veya geçerli bir PDF değil.", "{name}");
    }
}

/// With the user password as owner password, "no printing" would bind nobody.
#[test]
fn restrictions_apply_without_an_owner_password() {
    let ws = workspace("restricted");
    let source = save(&ws, "source.pdf", document("R", 1));
    let out = ws.join("out.pdf");
    let mut encrypt = |allow_print: bool, algorithm: &str| {
        let permissions = commands::security::EncryptionPermissions { allow_print, ..Default::default() };
        let result = run(commands::security::encrypt_pdf(
            text(&source),
            text(&out),
            "acilis".into(),
            String::new(),
            Some(permissions),
            Some(algorithm.into()),
        ));
        result.unwrap();
        Document::load(&out).unwrap()
    };
    for algorithm in ["aes128", "aes256"] {
        let doc = encrypt(false, algorithm);
        assert!(doc.authenticate_user_password("acilis").is_ok());
        assert!(doc.authenticate_owner_password("acilis").is_err());
        assert!(encrypt(true, algorithm).authenticate_owner_password("acilis").is_ok());
    }
}

#[test]
fn sanitizer_reaches_fields_annotations_and_pictures() {
    let ws = workspace("sanitizer");
    let mut doc = document("S", 1);
    let page_id = doc.page_iter().next().unwrap();
    let hidden = |name: &str| Object::string_literal(format!("GIZLI-{name}"));
    let mut add = |object: Dictionary| -> Object { doc.add_object(object).into() };
    let rect = || Object::from(vec![0.into(), 0.into(), 10.into(), 10.into()]);
    let script = add(dictionary! { "S" => "JavaScript", "JS" => hidden("SCRIPT") });
    let link = add(dictionary! {
        "Type" => "Annot", "Subtype" => "Link", "Rect" => rect(),
        "A" => dictionary! { "S" => "URI", "URI" => Object::string_literal("https://example.com") },
    });
    let note = add(dictionary! { "Type" => "Annot", "Subtype" => "Text", "Rect" => rect(), "Contents" => hidden("NOT") });
    let attachment = add(dictionary! {
        "Type" => "Annot", "Subtype" => "FileAttachment", "Rect" => rect(),
        "FS" => dictionary! { "Type" => "Filespec", "F" => hidden("DOSYA"), "EF" => dictionary! {} },
    });
    let camera = doc.add_object(Stream::new(dictionary! {}, b"GIZLI-KONUM".to_vec()));
    let look = doc.add_object(Stream::new(
        dictionary! { "BBox" => rect(), "Metadata" => camera },
        b"0 0 10 10 re f % GORUNUM".to_vec(),
    ));
    let page = doc.get_dictionary(page_id).unwrap();
    let field = page.get(b"Annots").unwrap().as_array().unwrap()[0].as_reference().unwrap();
    let field_dict = doc.get_dictionary_mut(field).unwrap();
    field_dict.set("AA", dictionary! { "K" => script });
    field_dict.set("AP", dictionary! { "N" => look });
    let annotations: Vec<Object> = vec![field.into(), link, note, attachment];
    doc.get_dictionary_mut(page_id).unwrap().set("Annots", annotations);
    let source = save(&ws, "source.pdf", doc);

    let report = run(commands::security::inspect_pdf_metadata(text(&source), None)).unwrap();
    assert!(report.has_javascript);
    assert_eq!((report.embedded_files_count, report.annotations_count, report.form_fields_count), (1, 2, 1));

    let out = ws.join("out.pdf");
    let mut clean = |annotations: bool, forms: bool| {
        run(commands::security::sanitize_pdf(text(&source), text(&out), None, annotations, forms)).unwrap();
        raw(&out)
    };
    let kept = clean(false, false);
    for name in ["SCRIPT", "DOSYA", "KONUM"] {
        assert!(!kept.contains(&format!("GIZLI-{name}")), "{name}");
    }
    assert!(kept.contains("GIZLI-NOT") && kept.contains("deger-S1") && kept.contains("example.com"));

    let bare = clean(true, true);
    assert!(!bare.contains("GIZLI-") && !bare.contains("deger-S1") && !bare.contains("/Widget"));
    // The field is part of the page now, and links are not comments.
    assert!(bare.contains("GORUNUM") && bare.contains("example.com"));
}

fn jpeg(color: image::ExtendedColorType, pixel: &[u8], orientation: Option<u8>) -> Vec<u8> {
    let mut bytes = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new(&mut bytes);
    image::ImageEncoder::write_image(encoder, &pixel.repeat(30 * 20), 30, 20, color).unwrap();
    if let Some(value) = orientation {
        let mut exif = b"\xFF\xE1\x00\x22Exif\0\0MM\x00\x2A\x00\x00\x00\x08\x00\x01\x01\x12\x00\x03\x00\x00\x00\x01\x00".to_vec();
        exif.extend([value, 0, 0, 0, 0, 0, 0]);
        bytes.splice(2..2, exif);
    }
    bytes
}

/// Two uncompressed grey pages of 4 x 2 and 2 x 4 pixels.
fn tiff() -> Vec<u8> {
    let mut bytes = b"II\x2A\x00\x08\x00\x00\x00".to_vec();
    for (index, (width, height)) in [(4u32, 2u32), (2, 4)].into_iter().enumerate() {
        let start = bytes.len() as u32;
        let data = start + 2 + 9 * 12 + 4;
        let next = if index == 0 { data + 8 } else { 0 };
        bytes.extend(9u16.to_le_bytes());
        let tags = [(256, width), (257, height), (258, 8), (259, 1), (262, 1), (273, data), (277, 1), (278, height), (279, 8)];
        for (tag, value) in tags {
            bytes.extend(u16::to_le_bytes(tag));
            bytes.extend(4u16.to_le_bytes());
            bytes.extend(1u32.to_le_bytes());
            bytes.extend(u32::to_le_bytes(value));
        }
        bytes.extend(next.to_le_bytes());
        bytes.extend([0x80; 8]);
    }
    bytes
}

#[test]
fn pictures_and_texts_become_pages() {
    use image::ExtendedColorType::{Rgb8, L8};
    let ws = workspace("pictures");
    let long_line = "Çağdaş yazılım ölçütü ğüşiöç İIı ".repeat(12);
    // ANSI text of an old Turkish program: "ŞİĞ"
    let files: [(&str, Vec<u8>); 7] = [
        ("rgb.jpg", jpeg(Rgb8, &[200, 10, 10], None)),
        ("gri.jpg", jpeg(L8, &[90], None)),
        ("donuk.jpg", jpeg(Rgb8, &[10, 200, 10], Some(6))),
        ("tarama.tif", tiff()),
        ("uzun.txt", format!("{long_line}\n{}", "satir\n".repeat(60)).into_bytes()),
        ("eski.txt", vec![0xDE, 0xDD, 0xD0]),
        ("bos.txt", Vec::new()),
    ];
    let inputs = files.iter().map(|(name, content)| {
        std::fs::write(ws.join(name), content).unwrap();
        text(&ws.join(name))
    });
    let out = ws.join("out.pdf");
    let result = run(commands::images::images_to_pdf(inputs.collect(), text(&out))).unwrap();
    let doc = Document::load(&out).unwrap();
    let pages: Vec<ObjectId> = doc.page_iter().collect();
    assert_eq!((result.total_pages, pages.len()), (8, 8));

    let sizes = pages.iter().map(|id| {
        let media_box = doc.get_dictionary(*id).unwrap().get(b"MediaBox").unwrap().as_array().unwrap();
        (media_box[2].as_float().unwrap() as i32, media_box[3].as_float().unwrap() as i32)
    });
    // The third picture was taken with the camera on its side.
    let expected = [(30, 20), (30, 20), (20, 30), (4, 2), (2, 4), (595, 842), (595, 842), (595, 842)];
    assert_eq!(sizes.collect::<Vec<_>>(), expected);

    let color_space = |page: usize| {
        let image = &doc.get_page_images(pages[page]).unwrap()[0];
        image.color_space.clone().unwrap()
    };
    assert_eq!([color_space(0), color_space(1)], ["DeviceRGB", "DeviceGray"]);
    let words = |page: u32| doc.extract_text(&[page]).unwrap();
    assert!(words(6).starts_with("Çağdaş yazılım ölçütü"));
    assert_eq!(words(6).matches("ölçütü").count(), 12);
    assert_eq!(words(8).trim(), "ŞİĞ");

    // The message names the file that could not be read.
    let broken = ws.join("bozuk.png");
    std::fs::write(&broken, b"bu bir resim degil").unwrap();
    let error = run(commands::images::images_to_pdf(vec![text(&broken)], text(&out))).unwrap_err();
    assert!(error.to_string().starts_with("\"bozuk.png\": "), "{error}");
}

/// Removing a password gives back the same content or says why it cannot.
/// `lopdf` accepts some passwords and then decrypts everything to garbage.
#[test]
fn removing_a_password_never_damages_the_content() {
    let ws = workspace("roundtrip");
    let source = save(&ws, "source.pdf", document("R", 2));
    let (locked, open) = (ws.join("locked.pdf"), ws.join("open.pdf"));
    let encrypt = |algorithm: &str, user: &str, owner: &str| {
        run(commands::security::encrypt_pdf(
            text(&source),
            text(&locked),
            user.into(),
            owner.into(),
            None,
            Some(algorithm.into()),
        ))
    };
    let opens_with = |password: &str| -> Result<bool, String> {
        run(commands::security::decrypt_pdf(text(&locked), text(&open), password.into()))
            .map_err(|error| error.to_string())?;
        let doc = Document::load(&open).unwrap();
        Ok(doc.extract_text(&[1, 2]).is_ok_and(|text| text.contains("R1") && text.contains("R2")))
    };

    encrypt("aes256", "Çağ123", "Şahıp").unwrap();
    assert_eq!([opens_with("Çağ123"), opens_with("Şahıp")], [Ok(true), Ok(true)]);

    encrypt("aes128", "gizli", "sahip").unwrap();
    assert_eq!(opens_with("gizli"), Ok(true));
    assert!(opens_with("sahip").unwrap_err().contains("eski tür şifrelemesi"));
    assert_eq!(opens_with("yanlis").unwrap_err(), "Parola yanlış.");
    // Only restricted: opens without a password, so any password will do.
    encrypt("aes128", "", "sahip").unwrap();
    assert_eq!(opens_with("sahip"), Ok(true));
    assert!(encrypt("aes128", "Çağ123", "").is_err());
}
