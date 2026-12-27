//! Print layout and rendering, checked on a memory bitmap.
//!
//! Nothing here talks to a printer except `print_to_pdf_file`, which is ignored
//! by default and spools "Microsoft Print to PDF" into a temporary file.

use lopdf::{dictionary, Dictionary, Document, Object, Stream};
use pdfkit_lib::ipc::{build_frame, Frame};
use pdfkit_lib::commands::printer::*;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::*;

const A4: (f64, f64) = (595.0, 842.0);

fn options() -> PrintOptions {
    PrintOptions {
        printer_name: "PDFKit test: no such printer".into(),
        doc_title: "test".into(),
        copies: 1,
        collate: true,
        orientation: Orientation::Auto,
        margins: MarginsMm {
            left: 0.0,
            right: 0.0,
            top: 0.0,
            bottom: 0.0,
        },
        grayscale: false,
        sizing: SizingMode::Fit,
        custom_scale: 100.0,
        pages_per_sheet: 1,
        page_order: PageOrder::Horizontal,
        page_borders: false,
        output_file: None,
    }
}

/// An A4 sheet without an unprintable rim.
fn a4_device(dpi: f64) -> DeviceGeometry {
    let size = (
        (A4.0 / 72.0 * dpi).round() as i32,
        (A4.1 / 72.0 * dpi).round() as i32,
    );
    DeviceGeometry {
        dpi: (dpi, dpi),
        paper: size,
        offset: (0, 0),
        printable: size,
    }
}

/// Memory device context with a white 32-bit bitmap selected into it.
struct Canvas {
    hdc: HDC,
    bitmap: HBITMAP,
    bits: *const u8,
    width: usize,
    height: usize,
}

impl Canvas {
    fn new(geometry: &DeviceGeometry) -> Self {
        let (width, height) = geometry.printable;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let hdc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(hdc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bitmap.is_null());
            SelectObject(hdc, bitmap);
            PatBlt(hdc, 0, 0, width, height, WHITENESS);
            Self {
                hdc,
                bitmap,
                bits: bits.cast(),
                width: width as usize,
                height: height as usize,
            }
        }
    }

    fn rgb(&self, x: usize, y: usize) -> [u8; 3] {
        assert!(x < self.width && y < self.height);
        let px = unsafe { std::slice::from_raw_parts(self.bits.add((y * self.width + x) * 4), 3) };
        [px[2], px[1], px[0]]
    }

    /// Column range of the pixels darker than mid-grey in a row.
    fn dark_span(&self, y: usize) -> Option<(usize, usize)> {
        let dark = |&x: &usize| self.rgb(x, y)[0] < 128;
        Some((
            (0..self.width).find(dark)?,
            (0..self.width).rev().find(dark)?,
        ))
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.hdc);
            DeleteObject(self.bitmap);
        }
    }
}

fn draw(
    geometry: &DeviceGeometry,
    options: &PrintOptions,
    pdf: Option<&NativePdf>,
    pages: &mut [SheetPage],
) -> Canvas {
    let canvas = Canvas::new(geometry);
    unsafe { draw_sheet(canvas.hdc, geometry, options, pdf, pages) }.unwrap();
    canvas
}

/// One page per entry: media box plus content stream.
fn pdf_bytes(pages: &[((f64, f64), &str, Dictionary)]) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    for ((w, h), content, extra) in pages {
        let content = doc.add_object(Stream::new(Dictionary::new(), content.as_bytes().to_vec()));
        let mut page = dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), Object::Real(*w as f32), Object::Real(*h as f32)],
            "Resources" => Dictionary::new(),
            "Contents" => content,
        };
        page.extend(extra);
        kids.push(doc.add_object(page).into());
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).unwrap();
    out
}

fn native(page: u32, pdf: &NativePdf) -> SheetPage {
    SheetPage {
        size_pt: pdf.page_size_pt(page).unwrap(),
        content: PageContent::Native(page),
        overlay: None,
    }
}

fn png(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba(pixel(x, y)));
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn near(actual: [u8; 3], expected: [u8; 3], tolerance: u8) {
    let ok = actual
        .iter()
        .zip(expected)
        .all(|(a, e)| a.abs_diff(e) <= tolerance);
    assert!(ok, "{actual:?} is not close to {expected:?}");
}

#[test]
fn copies_and_collation_expand_whole_sheets() {
    let plan = |pages: &[u32], copies, collate, per_sheet| {
        plan_sheets(
            pages,
            &PrintOptions {
                copies,
                collate,
                pages_per_sheet: per_sheet,
                ..options()
            },
        )
    };
    assert_eq!(plan(&[1, 2, 5], 2, true, 1), [[1], [2], [5], [1], [2], [5]]);
    assert_eq!(
        plan(&[1, 2, 5], 2, false, 1),
        [[1], [1], [2], [2], [5], [5]]
    );
    assert_eq!(
        plan(&[1, 2, 3], 2, true, 2),
        vec![vec![1, 2], vec![3], vec![1, 2], vec![3]]
    );
    assert_eq!(
        plan(&[1, 2, 3], 2, false, 2),
        vec![vec![1, 2], vec![1, 2], vec![3], vec![3]]
    );
    assert_eq!(plan(&[4], 0, true, 1), [[4]]);
}

#[test]
fn sizing_modes_and_margins() {
    // 600 DPI A4 with a 4 mm unprintable rim.
    let rim = 94;
    let paper = (4960, 7016);
    let device = DeviceGeometry {
        dpi: (600.0, 600.0),
        paper,
        offset: (rim, rim),
        printable: (paper.0 - 2 * rim, paper.1 - 2 * rim),
    };
    let margins = |mm| MarginsMm {
        left: mm,
        right: mm,
        top: mm,
        bottom: mm,
    };
    let place = |sizing, custom_scale, mm, page| {
        let options = PrintOptions {
            sizing,
            custom_scale,
            margins: margins(mm),
            ..options()
        };
        place_pages(&device, &options, &[page])[0]
    };

    // Fit: the A4 page fills the width between two 15 mm margins measured on paper.
    let fit = place(SizingMode::Fit, 0.0, 15.0, A4);
    let margin = (15.0 / 25.4 * 600.0) as i32;
    assert!(
        (fit.x + rim - margin).abs() <= 2 && (fit.width - (paper.0 - 2 * margin)).abs() <= 2,
        "{fit:?}"
    );
    assert!((f64::from(fit.height) / f64::from(fit.width) - A4.1 / A4.0).abs() < 1e-3);
    // Small pages grow with Fit but keep their size with Shrink; large ones shrink.
    let small = (200.0, 100.0);
    assert!(place(SizingMode::Fit, 0.0, 15.0, small).width > 4000);
    assert_eq!(place(SizingMode::Shrink, 0.0, 15.0, small).width, 1667);
    assert_eq!(place(SizingMode::Shrink, 0.0, 15.0, A4), fit);
    // Actual size ignores the margins and stays centred on the sheet.
    let actual = place(SizingMode::Actual, 0.0, 15.0, A4);
    assert_eq!((actual.width, actual.height), (4958, 7017));
    assert!(
        (actual.x + rim).abs() <= 2 && (actual.y + rim).abs() <= 2,
        "{actual:?}"
    );
    // Custom is a percentage of the real size.
    let half = place(SizingMode::Custom, 50.0, 15.0, A4);
    assert!(
        (half.width - 2479).abs() <= 1 && (half.x * 2 + half.width - device.printable.0).abs() <= 2
    );
    // Without margins the unprintable rim still counts.
    let edge = place(SizingMode::Fit, 0.0, 0.0, A4);
    assert!(edge.x >= 0 && edge.x + edge.width <= device.printable.0);
}

#[test]
fn pages_per_sheet_fill_cells_in_order() {
    let place = |per_sheet, order, landscape: bool| {
        let mut device = a4_device(100.0);
        if landscape {
            let flip = |(w, h)| (h, w);
            device.paper = flip(device.paper);
            device.printable = device.paper;
        }
        let options = PrintOptions {
            pages_per_sheet: per_sheet,
            page_order: order,
            ..options()
        };
        let rects = place_pages(&device, &options, &vec![A4; per_sheet as usize]);
        assert_eq!(rects.len(), per_sheet as usize);
        for (i, a) in rects.iter().enumerate() {
            assert!(
                a.x >= 0
                    && a.y >= 0
                    && a.x + a.width <= device.paper.0
                    && a.y + a.height <= device.paper.1
            );
            for b in &rects[i + 1..] {
                let apart = a.x + a.width <= b.x
                    || b.x + b.width <= a.x
                    || a.y + a.height <= b.y
                    || b.y + b.height <= a.y;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
        rects.iter().map(|r| (r.x, r.y)).collect::<Vec<_>>()
    };
    use PageOrder::{Horizontal, Vertical};

    let two = place(2, Horizontal, false);
    assert!(two[0].0 == two[1].0 && two[0].1 < two[1].1);
    let two = place(2, Horizontal, true);
    assert!(two[0].1 == two[1].1 && two[0].0 < two[1].0);
    let rows_first = place(4, Horizontal, false);
    assert!(rows_first[1].1 == rows_first[0].1 && rows_first[2].0 == rows_first[0].0);
    let columns_first = place(4, Vertical, false);
    assert_eq!(
        [
            columns_first[0],
            columns_first[2],
            columns_first[1],
            columns_first[3]
        ],
        rows_first[..]
    );
    let six = place(6, Horizontal, false);
    assert!(six[5].0 == six[1].0 && six[5].1 > six[3].1);
}

/// 0.24 pt bars are two device pixels at 600 DPI. They must stay black and white;
/// at the former 144 DPI they are half a pixel wide and melt into grey.
#[test]
fn hairlines_are_resolved_at_the_device_resolution() {
    let mut content = String::from("0 g\n");
    for i in 0..100 {
        content += &format!("{} 400 0.24 60 re\n", 100.08 + f64::from(i) * 0.48);
    }
    content += "f";
    let size = (595.2, 841.68); // whole pixels at 600 DPI: 4960 x 7014
    let pdf = NativePdf::open(&pdf_bytes(&[(size, &content, Dictionary::new())])).unwrap();

    let contrast = |dpi: f64| {
        let pixels = (
            (size.0 / 72.0 * dpi).round() as i32,
            (size.1 / 72.0 * dpi).round() as i32,
        );
        let device = DeviceGeometry {
            dpi: (dpi, dpi),
            paper: pixels,
            offset: (0, 0),
            printable: pixels,
        };
        let canvas = draw(&device, &options(), Some(&pdf), &mut [native(1, &pdf)]);
        let y = ((size.1 - 430.0) / 72.0 * dpi) as usize;
        let (from, to) = ((105.0 / 72.0 * dpi) as usize, (140.0 / 72.0 * dpi) as usize);
        let values: Vec<u8> = (from..to).map(|x| canvas.rgb(x, y)[1]).collect();
        i32::from(*values.iter().max().unwrap()) - i32::from(*values.iter().min().unwrap())
    };
    let (sharp, blurred) = (contrast(600.0), contrast(144.0));
    assert!(sharp > 240, "contrast at 600 DPI: {sharp}");
    // Only for comparison; the exact value depends on the Windows version.
    assert!(blurred < 120, "contrast at 144 DPI: {blurred}");
}

/// The page is rendered in several bands; edges must run through the seams.
#[test]
fn bands_join_without_seams() {
    // A vertical bar and a diagonal edge over the full page height.
    let content = "0 g 100 0 30 842 re f\n300 0 m 500 842 l 520 842 l 320 0 l f";
    let pdf = NativePdf::open(&pdf_bytes(&[(A4, content, Dictionary::new())])).unwrap();
    for dpi in [600.0, 1200.0] {
        let device = a4_device(dpi);
        let canvas = draw(&device, &options(), Some(&pdf), &mut [native(1, &pdf)]);
        let px = dpi / 72.0;
        let slack = 2.0 * dpi / 600.0;
        for y in (0..canvas.height - 1)
            .step_by(7)
            .chain(canvas.height - 3..canvas.height - 1)
        {
            let (first, last) = canvas
                .dark_span(y)
                .unwrap_or_else(|| panic!("row {y} is empty"));
            assert!(
                (first as f64 - 100.0 * px).abs() <= slack,
                "row {y}: bar starts at {first}"
            );
            let height = A4.1 - y as f64 / px;
            let edge = (320.0 + 200.0 * height / A4.1) * px;
            assert!(
                (last as f64 - edge).abs() <= slack,
                "row {y}: edge at {last}, expected {edge:.1}"
            );
        }
    }
}

#[test]
fn rotation_and_crop_box_are_applied() {
    let extra = dictionary! {
        "Rotate" => 90,
        "CropBox" => vec![100.into(), 100.into(), 300.into(), 500.into()],
    };
    // Red mark in the lower left corner of the crop box: upper left once rotated clockwise.
    let bytes = pdf_bytes(&[(A4, "1 0 0 rg 100 100 50 50 re f", extra)]);
    let pdf = NativePdf::open(&bytes).unwrap();
    let (w, h) = pdf.page_size_pt(1).unwrap();
    assert!(
        (w - 400.0).abs() < 0.1 && (h - 200.0).abs() < 0.1,
        "{w} x {h}"
    );
    let device = DeviceGeometry {
        dpi: (72.0, 72.0),
        paper: (400, 200),
        offset: (0, 0),
        printable: (400, 200),
    };
    let canvas = draw(&device, &options(), Some(&pdf), &mut [native(1, &pdf)]);
    near(canvas.rgb(25, 25), [255, 0, 0], 2);
    near(canvas.rgb(200, 100), [255, 255, 255], 0);
    near(canvas.rgb(25, 150), [255, 255, 255], 0);
}

#[test]
fn overlays_cover_the_page_and_blank_pages_stay_white() {
    let pdf = NativePdf::open(&pdf_bytes(&[(
        A4,
        "0 0 1 rg 0 421 595 421 re f",
        Dictionary::new(),
    )]))
    .unwrap();
    // Left half: opaque green. Right half: 50 % red. Top and bottom tenth: transparent black.
    let overlay = png(300, 400, |x, y| match (x < 150, (40..360).contains(&y)) {
        (_, false) => [0, 0, 0, 0],
        (true, _) => [0, 200, 0, 255],
        (false, _) => [255, 0, 0, 128],
    });
    let device = a4_device(150.0);
    let (w, h) = (device.paper.0 as usize, device.paper.1 as usize);
    let page = |content| SheetPage {
        size_pt: A4,
        content,
        overlay: Some(Layer::from_png(&overlay).unwrap()),
    };

    let canvas = draw(
        &device,
        &options(),
        Some(&pdf),
        &mut [page(PageContent::Native(1))],
    );
    near(canvas.rgb(w / 4, h / 20), [0, 0, 255], 2);
    near(canvas.rgb(w / 4, h / 4), [0, 200, 0], 2);
    near(canvas.rgb(w * 3 / 4, h / 4), [128, 0, 127], 3);
    near(canvas.rgb(w * 3 / 4, h * 3 / 4), [255, 127, 127], 3);

    // "Marks only": transparent parts are paper, not black ink.
    let canvas = draw(
        &device,
        &options(),
        Some(&pdf),
        &mut [page(PageContent::Blank)],
    );
    near(canvas.rgb(w / 4, h / 20), [255, 255, 255], 0);
    near(canvas.rgb(w * 3 / 4, h / 4), [255, 127, 127], 3);

    let gray = PrintOptions {
        grayscale: true,
        ..options()
    };
    let canvas = draw(
        &device,
        &gray,
        Some(&pdf),
        &mut [page(PageContent::Native(1))],
    );
    for y in (0..h).step_by(37) {
        for x in (0..w).step_by(41) {
            let [r, g, b] = canvas.rgb(x, y);
            assert!(r == g && g == b);
        }
    }
    near(canvas.rgb(w / 4, h / 4), [117, 117, 117], 3);
}

#[test]
fn raster_pages_from_pdfjs_share_the_layout() {
    let page = png(596, 842, |x, _| {
        if x < 298 {
            [10, 20, 30, 255]
        } else {
            [0, 0, 0, 0]
        }
    });
    let device = a4_device(300.0);
    let options = PrintOptions {
        pages_per_sheet: 2,
        page_borders: true,
        ..options()
    };
    let raster = |png: &[u8]| SheetPage {
        size_pt: A4,
        content: PageContent::Raster(Layer::from_png(png).unwrap()),
        overlay: None,
    };
    let canvas = draw(&device, &options, None, &mut [raster(&page), raster(&page)]);
    for rect in place_pages(&device, &options, &[A4, A4]) {
        let y = (rect.y + rect.height / 2) as usize;
        near(
            canvas.rgb((rect.x + rect.width / 4) as usize, y),
            [10, 20, 30],
            1,
        );
        near(
            canvas.rgb((rect.x + rect.width * 3 / 4) as usize, y),
            [255, 255, 255],
            0,
        );
        near(
            canvas.rgb((rect.x + rect.width - 1) as usize, y),
            [203, 213, 225],
            0,
        );
    }
}

#[test]
fn unreadable_files_ask_for_the_fallback_before_printing() {
    let job = |source_bytes: Vec<u8>, pages: Vec<u32>| DocumentJob {
        options: options(),
        source_path: String::new(),
        source_bytes: Some(source_bytes),
        pages,
        overlays: Vec::new(),
        marks_only: false,
    };
    // The printer name is invalid, so reaching the spooler would be an error.
    let response = print_document(job(b"not a pdf".to_vec(), vec![1]), |_, _| {}).unwrap();
    assert!(response.fallback_reason.is_some() && !response.job_cancelled);

    let one_page = pdf_bytes(&[(A4, "", Dictionary::new())]);
    let response = print_document(job(one_page.clone(), vec![1, 2]), |_, _| {}).unwrap();
    assert!(response.fallback_reason.is_some());
    assert!(print_document(job(one_page, vec![1]), |_, _| {}).is_err());
}

#[test]
fn frontend_payloads_deserialize() {
    let options = r#"{"printer_name":"P","doc_title":"T","copies":2,"collate":false,"orientation":"auto",
        "margins":{"left":15,"right":15,"top":15,"bottom":15},"grayscale":true,"sizing":"shrink",
        "custom_scale":100,"pages_per_sheet":4,"page_order":"vertical","page_borders":true}"#;
    let try_parse = |json: String, blobs: &[&[u8]]| {
        let meta: serde_json::Value = serde_json::from_str(&json).unwrap();
        PrintRequest::from_frame(&Frame::parse(build_frame(&meta, blobs).unwrap()).unwrap())
    };
    let parse = |json: String| try_parse(json, &[]).unwrap();
    let document = format!(
        r#"{{"document":{{"options":{options},"source_path":"C:\\a.pdf","pages":[1,3],
            "overlays":[{{"page":1}},{{"page":3}}],"marks_only":false}}}}"#
    );
    assert!(try_parse(document.clone(), &[b"a"]).is_err());
    let PrintRequest::Document(job) = try_parse(document.clone(), &[b"a", b"b"]).unwrap() else {
        panic!()
    };
    assert!(job.source_bytes.is_none());
    let PrintRequest::Document(job) = try_parse(document, &[b"a", b"b", b"%PDF"]).unwrap() else {
        panic!()
    };
    assert_eq!((&job.overlays[0].png[..], &job.overlays[1].png[..]), (&b"a"[..], &b"b"[..]));
    assert_eq!(job.source_bytes.as_deref(), Some(&b"%PDF"[..]));
    assert_eq!(job.options.sizing, SizingMode::Shrink);
    assert!(matches!(
        parse(format!(
            r#"{{"begin":{{"options":{options},"pages":[1]}}}}"#
        )),
        PrintRequest::Begin { .. }
    ));
    let sheet = r#"{"sheet":{"session":1,"pages":[{"width_pt":595.3,"height_pt":842}]}}"#;
    let PrintRequest::Sheet { session: 1, pages } = try_parse(sheet.into(), &[b"x"]).unwrap() else {
        panic!()
    };
    assert_eq!(pages[0].png, b"x");
    assert!(try_parse(sheet.into(), &[]).is_err());
    assert!(matches!(
        parse(r#"{"end":{"session":1}}"#.into()),
        PrintRequest::End { session: 1 }
    ));
    assert!(matches!(
        parse(r#"{"abort":{"session":1}}"#.into()),
        PrintRequest::Abort { session: 1 }
    ));
}

/// Files saved by PDFKit contain their annotations twice: baked into the page and
/// as editor data. The frontend sends the latter, so the baked copy must go.
#[test]
fn baked_annotations_are_not_printed_twice() {
    use pdfkit_lib::commands::annotate;
    let dir = std::env::temp_dir().join(format!("pdfkit_print_src_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (plain, saved) = (dir.join("plain.pdf"), dir.join("saved.pdf"));
    std::fs::write(
        &plain,
        pdf_bytes(&[(A4, "0 0 1 rg 0 0 100 100 re f", Dictionary::new())]),
    )
    .unwrap();
    let overlay = annotate::PageOverlay {
        page: 1,
        png_data: png(60, 84, |_, y| [0, 0, 0, if y < 42 { 255 } else { 0 }]),
        replace_page_content: false,
        bbox: None,
        texts: Vec::new(),
    };
    let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
    let editor_data = Some(r#"{"1":[{"id":"a","type":"rect"}]}"#.to_string());
    annotate::apply_overlays(&plain, None, &saved, vec![overlay], editor_data).unwrap();

    let device = a4_device(72.0);
    let center_and_corner = |bytes: &[u8]| {
        let pdf = NativePdf::open(bytes).unwrap();
        let canvas = draw(&device, &options(), Some(&pdf), &mut [native(1, &pdf)]);
        (canvas.rgb(300, 200), canvas.rgb(50, 800))
    };
    assert_eq!(
        center_and_corner(&std::fs::read(&saved).unwrap()),
        ([0, 0, 0], [0, 0, 255])
    );
    assert_eq!(
        center_and_corner(&load_source(&path(&saved)).unwrap()),
        ([255, 255, 255], [0, 0, 255])
    );
    // Ordinary files are passed through byte for byte.
    assert_eq!(
        load_source(&path(&plain)).unwrap(),
        std::fs::read(&plain).unwrap()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Full spooler path without paper. Run with:
/// `cargo test --test print_tests -- --ignored`
#[test]
#[ignore = "spools a job to Microsoft Print to PDF"]
fn print_to_pdf_file() {
    const PRINTER: &str = "Microsoft Print to PDF";
    let dir = std::env::temp_dir().join(format!("pdfkit_print_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wait_for_pages = |path: &std::path::Path| {
        // The spooler writes the file after EndDoc has returned.
        for _ in 0..150 {
            if let Ok(doc) = Document::load(path) {
                return doc.get_pages().len();
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        panic!("no output from {PRINTER}");
    };
    let to_file = |file: &str| PrintOptions {
        printer_name: PRINTER.into(),
        output_file: Some(dir.join(file)),
        ..options()
    };

    let landscape = (A4.1, A4.0);
    let bytes = pdf_bytes(&[
        (A4, "0 g 100 100 200 20 re f", Dictionary::new()),
        (landscape, "1 0 0 rg 100 100 200 20 re f", Dictionary::new()),
    ]);
    let mut steps = Vec::new();
    let response = print_document(
        DocumentJob {
            options: PrintOptions {
                copies: 2,
                ..to_file("native.pdf")
            },
            source_path: String::new(),
            source_bytes: Some(bytes),
            pages: vec![1, 2],
            overlays: Vec::new(),
            marks_only: false,
        },
        |done, total| steps.push((done, total)),
    )
    .unwrap();
    assert!(response.fallback_reason.is_none());
    assert_eq!(steps, [(1, 4), (2, 4), (3, 4), (4, 4)]);
    assert_eq!(wait_for_pages(&dir.join("native.pdf")), 4);
    let printed = std::fs::read(dir.join("native.pdf")).unwrap();
    let printed = NativePdf::open(&printed).unwrap();
    let is_wide = |page| printed.page_size_pt(page).map(|(w, h)| w > h).unwrap();
    assert_eq!([1, 2, 3, 4].map(is_wide), [false, true, false, true]);

    let session = begin_session(to_file("fallback.pdf"));
    for _ in 0..3 {
        let png = png(100, 141, |x, _| [x as u8, 0, 0, 255]);
        send_sheet(
            session,
            vec![RasterPage {
                png,
                width_pt: A4.0,
                height_pt: A4.1,
            }],
        )
        .unwrap();
    }
    end_session(session).unwrap();
    assert!(end_session(session).is_err());
    assert_eq!(wait_for_pages(&dir.join("fallback.pdf")), 3);
    let _ = std::fs::remove_dir_all(&dir);
}
