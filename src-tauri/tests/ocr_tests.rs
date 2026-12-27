//! Text recognition and the searchable text layer. Run with: `cargo test`.

use lopdf::content::Content;
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use pdfkit_lib::commands::ocr::engine::{
    available_languages, GrayPage, PlacedLine, PlacedWord, Recogniser, RecognisedPage,
};
use pdfkit_lib::commands::ocr::text_layer::PageText;
use pdfkit_lib::commands::ocr::{self, OcrSession};
use pdfkit_lib::commands::security;
use pdfkit_lib::PdfError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

const TURKISH: &str = "ÖĞRENCİ ışık şeker çağ GÜNEŞ";
static COUNTER: AtomicU32 = AtomicU32::new(0);

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pdfkit_ocr_{}_{}_{}",
        name,
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run<F: std::future::Future>(fut: F) -> F::Output {
    tauri::async_runtime::block_on(fut)
}

// ---------------------------------------------------------------------------
// Building and reading PDFs
// ---------------------------------------------------------------------------

struct TestPage {
    content: String,
    crop: Option<[i64; 4]>,
    rotate: i64,
}

impl TestPage {
    fn new(content: &str) -> Self {
        Self { content: content.into(), crop: None, rotate: 0 }
    }
}

const MEDIA: [i64; 4] = [-20, 10, 420, 610];

fn numbers(values: [i64; 4]) -> Object {
    Object::Array(values.into_iter().map(Object::Integer).collect())
}

/// MediaBox and Resources sit on the page tree root, as many producers do it.
/// `/F1` is Helvetica, `/Im1` a one-pixel image.
fn make_pdf(path: &Path, pages: &[TestPage]) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let image = doc.add_object(Stream::new(
        dictionary! {
            "Type" => "XObject", "Subtype" => "Image", "Width" => 1, "Height" => 1,
            "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
        },
        vec![0xFF],
    ));
    let resources = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font },
        "XObject" => dictionary! { "Im1" => image },
    });
    let mut kids: Vec<Object> = Vec::new();
    for page in pages {
        let content = doc.add_object(Stream::new(dictionary! {}, page.content.clone().into_bytes()));
        let mut dict = dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content, "Rotate" => page.rotate,
        };
        if let Some(crop) = page.crop {
            dict.set("CropBox", numbers(crop));
        }
        kids.push(doc.add_object(dict).into());
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        dictionary! {
            "Type" => "Pages", "Kids" => kids, "Count" => count,
            "MediaBox" => numbers(MEDIA), "Resources" => resources,
        }
        .into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

/// A full-page picture, as in a scanned document.
const SCAN: &str = "q 440 0 0 600 -20 10 cm /Im1 Do Q";

fn page_id(doc: &Document, page: u32) -> ObjectId {
    doc.get_pages()[&page]
}

/// One line of `text`, 24 px high, each word 100 px wide and 120 px apart.
fn line_of(text: &str, x: f64, y: f64) -> PlacedLine {
    let words = text
        .split(' ')
        .enumerate()
        .map(|(i, word)| PlacedWord { text: word.into(), x: x + 120.0 * i as f64, y, width: 100.0 })
        .collect();
    PlacedLine { words, font_size: 24.0, angle: 0.0 }
}

fn recognised(text: &str) -> RecognisedPage {
    RecognisedPage { width: 880.0, height: 1200.0, lines: vec![line_of(text, 100.0, 200.0)] }
}

fn layer_count(doc: &Document, page: u32) -> usize {
    String::from_utf8_lossy(&doc.get_page_content(page_id(doc, page)))
        .matches("/PDFKit_OCR BMC")
        .count()
}

fn glyphless_fonts(doc: &Document) -> usize {
    doc.objects
        .values()
        .filter_map(|o| o.as_dict().ok())
        .filter(|d| {
            d.get(b"Subtype").and_then(Object::as_name).is_ok_and(|s| s == b"Type0")
                && d.get(b"BaseFont").and_then(Object::as_name).is_ok_and(|s| s == b"PDFKitGlyphless")
        })
        .count()
}

/// A word as a viewer would place it: start, end and slope on the displayed
/// page, in points from its top left corner.
struct ShownWord {
    start: (f64, f64),
    end: (f64, f64),
    code_count: usize,
}

/// Reads the layer back and maps it to the display with the transform pdf.js
/// uses (`PageViewport`), written out here independently of the code under test.
fn shown_words(doc: &Document, page: u32, view: [f64; 4], rotate: i64) -> Vec<ShownWord> {
    let [x0, y0, x1, y1] = view;
    let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    let (a, b, c, d) = match rotate {
        90 => (0.0, 1.0, 1.0, 0.0),
        180 => (-1.0, 0.0, 0.0, 1.0),
        270 => (0.0, -1.0, -1.0, 0.0),
        _ => (1.0, 0.0, 0.0, -1.0),
    };
    let (ox, oy) = if a == 0.0 { (cy - y0, cx - x0) } else { (cx - x0, cy - y0) };
    let view_point = |x: f64, y: f64| {
        (a * x + c * y + ox - a * cx - c * cy, b * x + d * y + oy - b * cx - d * cy)
    };

    let content = Content::decode(&doc.get_page_content(page_id(doc, page))).unwrap();
    let value = |o: &Object| f64::from(o.as_float().unwrap());
    let (mut size, mut stretch, mut matrix) = (0.0, 100.0, [0.0; 6]);
    let mut words = Vec::new();
    for op in &content.operations {
        match op.operator.as_str() {
            "EMC" => break,
            "Tf" => size = value(&op.operands[1]),
            "Tz" => stretch = value(&op.operands[0]),
            "Tm" => {
                for (slot, operand) in matrix.iter_mut().zip(&op.operands) {
                    *slot = value(operand);
                }
            }
            "Tj" => {
                let codes = op.operands[0].as_str().unwrap();
                if codes == [0, 0x20] {
                    continue;
                }
                let code_count = codes.len() / 2;
                let length = code_count as f64 * 0.5 * size * stretch / 100.0;
                let [ma, mb, _, _, x, y] = matrix;
                words.push(ShownWord {
                    start: view_point(x, y),
                    end: view_point(x + ma * length, y + mb * length),
                    code_count,
                });
            }
            _ => {}
        }
    }
    words
}

fn assert_near(actual: (f64, f64), expected: (f64, f64), what: &str) {
    assert!(
        (actual.0 - expected.0).abs() < 0.1 && (actual.1 - expected.1).abs() < 0.1,
        "{what}: {actual:?} instead of {expected:?}"
    );
}

// ---------------------------------------------------------------------------
// Text layer
// ---------------------------------------------------------------------------

#[test]
fn layer_text_and_position_survive_every_rotation() {
    let ws = workspace("rotations");
    // The page's own content leaves a scaled coordinate system behind, which
    // must not affect the layer.
    let content = format!("{SCAN} 0.5 0 0 0.5 30 30 cm");
    for (crop, view) in [
        (None, [-20.0, 10.0, 420.0, 610.0]),
        (Some([0, 50, 400, 550]), [0.0, 50.0, 400.0, 550.0]),
        // Reaches past the MediaBox, so viewers clip it.
        (Some([100, 100, 900, 900]), [100.0, 100.0, 420.0, 610.0]),
    ] {
        for rotate in [0, 90, 180, 270] {
            let src = ws.join("src.pdf");
            let out = ws.join(format!("out_{rotate}.pdf"));
            make_pdf(&src, &[TestPage { content: content.clone(), crop, rotate }]);

            let (w, h) = (view[2] - view[0], view[3] - view[1]);
            let (shown_w, shown_h) = if rotate % 180 == 0 { (w, h) } else { (h, w) };
            // Raster at two pixels per point.
            let page = RecognisedPage {
                width: shown_w * 2.0,
                height: shown_h * 2.0,
                lines: vec![line_of(TURKISH, 30.0, 200.0)],
            };
            let mut session = OcrSession::open(&src).unwrap();
            session.set_result(1, page);
            session.save_pdf(&out).unwrap();

            let doc = Document::load(&out).unwrap();
            assert_eq!(doc.extract_text(&[1]).unwrap().trim_end(), TURKISH);

            let words = shown_words(&doc, 1, view, rotate);
            let expected: Vec<&str> = TURKISH.split(' ').collect();
            assert_eq!(words.len(), expected.len());
            for (i, word) in words.iter().enumerate() {
                let x = 15.0 + 60.0 * i as f64;
                let what = format!("word {i}, rotation {rotate}, crop {crop:?}");
                assert_eq!(word.code_count, expected[i].chars().count());
                assert_near(word.start, (x, 100.0), &format!("start of {what}"));
                assert_near(word.end, (x + 50.0, 100.0), &format!("end of {what}"));
            }
        }
    }
}

#[test]
fn skewed_line_keeps_its_slope() {
    let ws = workspace("skew");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    make_pdf(&src, &[TestPage { content: SCAN.into(), crop: None, rotate: 90 }]);
    let line = PlacedLine {
        words: vec![PlacedWord { text: "eğik".into(), x: 200.0, y: 300.0, width: 100.0 }],
        font_size: 24.0,
        angle: 0.1,
    };
    let mut session = OcrSession::open(&src).unwrap();
    session.set_result(1, RecognisedPage { width: 1200.0, height: 880.0, lines: vec![line] });
    session.save_pdf(&out).unwrap();

    let words = shown_words(&Document::load(&out).unwrap(), 1, [-20.0, 10.0, 420.0, 610.0], 90);
    assert_near(words[0].start, (100.0, 150.0), "start");
    // Clockwise on screen: the line runs downwards.
    let end = (100.0 + 50.0 * 0.1_f64.cos(), 150.0 + 50.0 * 0.1_f64.sin());
    assert_near(words[0].end, end, "end");
}

#[test]
fn pages_share_one_font_and_the_file_barely_grows() {
    let ws = workspace("shared_font");
    let (src, out) = (ws.join("src.pdf"), ws.join("out.pdf"));
    let pages: Vec<TestPage> = (0..5).map(|_| TestPage::new(SCAN)).collect();
    make_pdf(&src, &pages);

    let mut session = OcrSession::open(&src).unwrap();
    for page in 1..=5 {
        session.set_result(page, recognised(TURKISH));
    }
    let result = session.save_pdf(&out).unwrap();
    assert_eq!(result.total_pages, 5);

    let doc = Document::load(&out).unwrap();
    assert_eq!(glyphless_fonts(&doc), 1);
    for page in 1..=5 {
        assert_eq!(layer_count(&doc, page), 1);
        assert_eq!(doc.extract_text(&[page]).unwrap().trim_end(), TURKISH);
        // The inherited resources are still there next to the new font.
        let fonts = doc.get_page_fonts(page_id(&doc, page)).unwrap();
        assert!(fonts.contains_key(b"F1".as_slice()) && fonts.contains_key(b"PKOcr".as_slice()));
    }
    let growth = std::fs::metadata(&out).unwrap().len() - std::fs::metadata(&src).unwrap().len();
    assert!(growth < 6000, "grew by {growth} bytes");
}

#[test]
fn pages_are_told_apart_by_the_text_they_hold() {
    let ws = workspace("inspect");
    let src = ws.join("src.pdf");
    let text = "BT /F1 12 Tf 50 500 Td (This page already has its own selectable text.) Tj ET";
    make_pdf(
        &src,
        &[
            TestPage::new(SCAN),
            TestPage::new(text),
            TestPage::new(&format!("{SCAN} BT /F1 9 Tf 200 20 Td (Sayfa 3 / 5) Tj ET")),
            TestPage::new("BT /F1 12 Tf 50 500 Td (Kapak) Tj ET"),
            TestPage::new(&format!("{SCAN} 3 Tr {text}")),
        ],
    );
    let states: Vec<PageText> =
        OcrSession::open(&src).unwrap().pages().iter().map(|p| p.text).collect();
    use PageText::{None, Present};
    assert_eq!(states, [None, Present, None, Present, Present]);
}

#[test]
fn a_page_never_gets_a_second_layer() {
    let ws = workspace("second_layer");
    let (src, once, twice) = (ws.join("src.pdf"), ws.join("once.pdf"), ws.join("twice.pdf"));
    make_pdf(&src, &[TestPage::new(SCAN), TestPage::new(SCAN)]);

    let mut session = OcrSession::open(&src).unwrap();
    session.set_result(1, recognised("eski metin"));
    session.save_pdf(&once).unwrap();
    // Saving the same session again must not add anything either.
    session.save_pdf(&once).unwrap();
    assert_eq!(layer_count(&Document::load(&once).unwrap(), 1), 1);

    let mut session = OcrSession::open(&once).unwrap();
    let states: Vec<PageText> = session.pages().iter().map(|p| p.text).collect();
    assert_eq!(states, [PageText::Layer, PageText::None]);

    // What the UI does when the user insists on scanning again.
    session.set_result(1, recognised(TURKISH));
    session.set_result(2, recognised(TURKISH));
    session.save_pdf(&twice).unwrap();
    let doc = Document::load(&twice).unwrap();
    assert_eq!(glyphless_fonts(&doc), 1);
    for page in [1, 2] {
        assert_eq!(layer_count(&doc, page), 1);
        assert_eq!(doc.extract_text(&[page]).unwrap().trim_end(), TURKISH);
    }
    let layers = doc
        .objects
        .values()
        .filter(|o| o.as_stream().is_ok_and(|s| s.dict.has(b"PDFKit_OCR")))
        .count();
    assert_eq!(layers, 2, "the replaced layer is still in the file");
}

#[test]
fn a_layer_merged_into_the_page_content_is_still_replaced() {
    let ws = workspace("merged_layer");
    let (src, merged, out) = (ws.join("src.pdf"), ws.join("merged.pdf"), ws.join("out.pdf"));
    make_pdf(&src, &[TestPage::new(SCAN)]);
    let mut session = OcrSession::open(&src).unwrap();
    session.set_result(1, recognised("eski metin"));
    session.save_pdf(&merged).unwrap();

    // Another tool concatenates the content streams, losing our stream key.
    let mut doc = Document::load(&merged).unwrap();
    let page = page_id(&doc, 1);
    let joined = doc.get_page_content(page);
    let stream = doc.add_object(Stream::new(dictionary! {}, joined));
    doc.get_dictionary_mut(page).unwrap().set("Contents", stream);
    doc.save(&merged).unwrap();

    let mut session = OcrSession::open(&merged).unwrap();
    assert_eq!(session.pages()[0].text, PageText::Layer);
    session.set_result(1, recognised(TURKISH));
    session.save_pdf(&out).unwrap();
    let doc = Document::load(&out).unwrap();
    assert_eq!(layer_count(&doc, 1), 1);
    assert_eq!(doc.extract_text(&[1]).unwrap().trim_end(), TURKISH);
    assert!(String::from_utf8_lossy(&doc.get_page_content(page_id(&doc, 1))).contains("/Im1 Do"));
}

#[test]
fn saving_over_the_input_replaces_it_and_leaves_no_temp_file() {
    let ws = workspace("in_place");
    let src = ws.join("belge.pdf");
    make_pdf(&src, &[TestPage::new(SCAN)]);
    let mut session = OcrSession::open(&src).unwrap();
    session.set_result(1, recognised(TURKISH));
    session.save_pdf(&src).unwrap();
    assert_eq!(layer_count(&Document::load(&src).unwrap(), 1), 1);
    assert_eq!(std::fs::read_dir(&ws).unwrap().count(), 1);
}

#[test]
fn encrypted_input_is_refused() {
    let ws = workspace("encrypted");
    let src = ws.join("src.pdf");
    make_pdf(&src, &[TestPage::new(SCAN)]);
    // With a password to open, and with an owner password only.
    for user_password in ["gizli", ""] {
        let locked = ws.join(format!("locked{}.pdf", user_password.len()));
        run(security::encrypt_pdf(
            src.to_string_lossy().into_owned(),
            locked.to_string_lossy().into_owned(),
            user_password.into(),
            "sahip".into(),
            None,
            None,
        ))
        .unwrap();
        let result = run(ocr::ocr_start(locked.to_string_lossy().into_owned()));
        assert!(matches!(result, Err(PdfError::Encrypted)), "{user_password:?}: {result:?}");
    }
}

#[test]
fn recognised_text_is_saved_as_utf8() {
    let ws = workspace("txt");
    let (src, out) = (ws.join("src.pdf"), ws.join("metin.txt"));
    make_pdf(&src, &[TestPage::new(SCAN)]);
    let mut session = OcrSession::open(&src).unwrap();
    assert!(session.save_text(&out).is_err(), "nothing recognised yet");
    session.set_result(1, recognised(TURKISH));
    session.save_text(&out).unwrap();
    assert!(std::fs::read_to_string(&out).unwrap().contains(TURKISH));
}

// ---------------------------------------------------------------------------
// Recognition (needs the Turkish OCR component of Windows)
// ---------------------------------------------------------------------------

/// Rendered with Pillow: Arial 50 px, first baseline at (100, 120).
const FIXTURE_LINES: [&str; 3] = [
    TURKISH,
    "Küçük çocuk soğuk bir günde İstanbul'a gitti.",
    "Fatura tutarı 1.250 lira, son ödeme günü salı.",
];

fn fixture() -> image::GrayImage {
    image::load_from_memory(include_bytes!("fixtures/ocr_turkish.png")).unwrap().into_luma8()
}

fn turkish_recogniser() -> Option<Recogniser> {
    let installed = available_languages().unwrap_or_default();
    let Some(turkish) = installed.iter().find(|l| l.tag.starts_with("tr")) else {
        eprintln!("skipped: the Turkish OCR language is not installed");
        return None;
    };
    Some(Recogniser::new(&turkish.tag).unwrap())
}

fn to_page(image: image::GrayImage) -> GrayPage {
    GrayPage::new(image.width(), image.height(), image.into_raw()).unwrap()
}

#[test]
fn turkish_text_is_recognised_where_it_stands() {
    let Some(recogniser) = turkish_recogniser() else { return };
    let page = recogniser.recognise(to_page(fixture())).unwrap();
    assert_eq!(page.text().lines().collect::<Vec<_>>(), FIXTURE_LINES);

    let first = &page.lines[0];
    assert!((first.words[0].x - 100.0).abs() < 8.0, "{first:?}");
    assert!(first.words.iter().all(|w| (w.y - 120.0).abs() < 4.0), "{first:?}");
    assert!((first.font_size - 50.0).abs() < 6.0, "{first:?}");
}

#[test]
fn pages_beyond_the_size_limit_are_read_in_bands() {
    let Some(recogniser) = turkish_recogniser() else { return };
    // Three copies below each other, far taller than the limit allows.
    let one = fixture();
    let mut tall = image::GrayImage::from_pixel(one.width(), one.height() * 3, image::Luma([255]));
    for i in 0..3 {
        image::imageops::replace(&mut tall, &one, 0, i64::from(one.height() * i));
    }
    let whole = recogniser.recognise_with_limit(to_page(tall.clone()), 10_000).unwrap();
    assert_eq!(whole.lines.len(), 9);
    for limit in [1500, 1000, 700] {
        let page = recogniser.recognise_with_limit(to_page(tall.clone()), limit).unwrap();
        // Shrunk to fit, single letters may be misread, but every line must be
        // found exactly once and in place.
        assert_eq!(page.lines.len(), 9, "limit {limit}: {}", page.text());
        for (a, b) in whole.lines.iter().zip(&page.lines) {
            assert!((a.words[0].x - b.words[0].x).abs() < 8.0, "limit {limit}");
            assert!((a.words[0].y - b.words[0].y).abs() < 8.0, "limit {limit}");
        }
    }
}

#[test]
fn blank_and_tiny_images_yield_no_text() {
    let Some(recogniser) = turkish_recogniser() else { return };
    for (w, h) in [(10, 10), (333, 77)] {
        let page = GrayPage::new(w, h, vec![0xFF; (w * h) as usize]).unwrap();
        assert_eq!(recogniser.recognise(page).unwrap().word_count(), 0);
    }
    assert!(GrayPage::new(10, 10, vec![0; 99]).is_err());
}

#[test]
fn unknown_language_is_reported() {
    assert!(Recogniser::new("xx-YY").is_err());
    assert!(Recogniser::new("tr; calc").is_err());
}
