//! Colour fidelity of the "balanced" / "maximum" compression levels.
//!
//! Every test decodes the image XObject before and after compression and
//! compares pixels, so a wrong /ColorSpace, component count or filter shows up
//! as a colour error instead of passing silently.

use flate2::{write::ZlibEncoder, Compression};
use image::{codecs::jpeg::JpegEncoder, ExtendedColorType};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use pdfkit_lib::commands::compress::compress_pdf;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pdfkit_compress_{}_{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn name(value: &str) -> Object {
    Object::Name(value.as_bytes().to_vec())
}

fn flate(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn jpeg(pixels: &[u8], w: u32, h: u32, color: ExtendedColorType) -> Vec<u8> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, 98)
        .encode(pixels, w, h, color)
        .unwrap();
    out
}

/// Photo-like content: smooth gradients plus mild noise that Flate cannot squeeze.
fn photo(w: u32, h: u32, components: usize) -> Vec<u8> {
    let mut seed = 0x1234_5678u32;
    let mut out = Vec::with_capacity(w as usize * h as usize * components);
    for y in 0..h {
        for x in 0..w {
            for c in 0..components {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 24) as f32 / 255.0 * 10.0 - 5.0;
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                let base = match c % 3 {
                    0 => 40.0 + 180.0 * fx,
                    1 => 210.0 - 150.0 * fy,
                    _ => 60.0 + 120.0 * (fx * 6.0 + fy * 4.0).sin().abs(),
                };
                out.push((base + noise).clamp(0.0, 255.0) as u8);
            }
        }
    }
    out
}

fn image_dict(w: u32, h: u32, color_space: Object) -> Dictionary {
    dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => w,
        "Height" => h,
        "ColorSpace" => color_space,
        "BitsPerComponent" => 8,
    }
}

fn with(mut dict: Dictionary, key: &str, value: Object) -> Dictionary {
    dict.set(key, value);
    dict
}

/// One page per image. Padding makes sure the file shrinks even when no image
/// may be touched, so the "already optimised" guard never hides the result.
fn save_and_compress(mut doc: Document, images: &[ObjectId], level: &str) -> Document {
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for &image in images {
        let mut content = b"q 200 0 0 200 0 0 cm /Im0 Do Q\n".to_vec();
        content.resize(20_000, b' ');
        let content = doc.add_object(Stream::new(Dictionary::new(), content));
        kids.push(Object::Reference(doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 200.into(), 200.into()],
            "Resources" => dictionary! { "XObject" => dictionary! { "Im0" => image } },
            "Contents" => content,
        })));
    }
    let count = kids.len() as i64;
    doc.objects.insert(
        pages_id,
        dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);

    let dir = TempDir::new();
    let (src, dst) = (dir.0.join("in.pdf"), dir.0.join("out.pdf"));
    doc.save(&src).unwrap();
    let result = tauri::async_runtime::block_on(compress_pdf(
        src.to_string_lossy().into_owned(),
        dst.to_string_lossy().into_owned(),
        Some(level.into()),
    ))
    .unwrap();
    assert!(!result.already_optimized);
    Document::load(&dst).unwrap()
}

fn image_stream(doc: &Document, page: u32) -> &Stream {
    let page_id = doc.get_pages()[&page];
    let resources = doc
        .get_dictionary(page_id)
        .unwrap()
        .get(b"Resources")
        .unwrap()
        .as_dict()
        .unwrap();
    let id = resources
        .get(b"XObject")
        .unwrap()
        .as_dict()
        .unwrap()
        .get(b"Im0")
        .unwrap()
        .as_reference()
        .unwrap();
    doc.get_object(id).unwrap().as_stream().unwrap()
}

fn soft_mask<'a>(doc: &'a Document, stream: &Stream) -> &'a Stream {
    let id = stream.dict.get(b"SMask").unwrap().as_reference().unwrap();
    doc.get_object(id).unwrap().as_stream().unwrap()
}

fn is_jpeg(stream: &Stream) -> bool {
    stream.filters().is_ok_and(|f| f == [b"DCTDecode"])
}

/// Decodes a re-encoded image strictly: the JPEG component count, its size and
/// the dictionary have to agree. Returns (components, width, height, samples).
fn decode_result(stream: &Stream) -> (usize, u32, u32, Vec<u8>) {
    assert!(
        is_jpeg(stream),
        "expected DCTDecode, got {:?}",
        stream.dict.get(b"Filter")
    );
    assert!(!stream.dict.has(b"DecodeParms"));
    assert_eq!(
        stream
            .dict
            .get(b"BitsPerComponent")
            .unwrap()
            .as_i64()
            .unwrap(),
        8
    );
    let img =
        image::load_from_memory_with_format(&stream.content, image::ImageFormat::Jpeg).unwrap();
    assert_eq!(
        stream.dict.get(b"Width").unwrap().as_i64().unwrap(),
        i64::from(img.width())
    );
    assert_eq!(
        stream.dict.get(b"Height").unwrap().as_i64().unwrap(),
        i64::from(img.height())
    );
    let components = img.color().channel_count() as usize;
    (components, img.width(), img.height(), img.into_bytes())
}

fn mean_error(a: &[u8], b: &[u8]) -> f64 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(x, y)| f64::from(x.abs_diff(*y)))
        .sum::<f64>()
        / a.len() as f64
}

/// Compresses a single image and checks it was re-encoded with the same colours.
fn assert_reencoded(
    mut doc: Document,
    dict: Dictionary,
    data: Vec<u8>,
    original: &[u8],
    components: usize,
) {
    let color_space = dict.get(b"ColorSpace").unwrap().clone();
    let before = data.len();
    let id = doc.add_object(Stream::new(dict, data));
    let out = save_and_compress(doc, &[id], "maximum");
    let stream = image_stream(&out, 1);
    let (found, _, _, pixels) = decode_result(stream);
    assert_eq!(found, components);
    assert_eq!(stream.dict.get(b"ColorSpace").unwrap(), &color_space);
    assert!(stream.content.len() < before);
    let error = mean_error(original, &pixels);
    assert!(error < 5.0, "mean colour error {error:.2}");
}

/// Compresses a single image and checks that neither pixels nor dictionary changed.
fn assert_untouched(mut doc: Document, dict: Dictionary, data: Vec<u8>) {
    let id = doc.add_object(Stream::new(dict.clone(), data.clone()));
    let out = save_and_compress(doc, &[id], "maximum");
    let stream = image_stream(&out, 1);
    if dict.has(b"Filter") {
        assert_eq!(stream.content, data);
        assert_eq!(
            stream.dict.get(b"Filter").unwrap(),
            dict.get(b"Filter").unwrap()
        );
    } else {
        assert_eq!(stream.get_plain_content().unwrap(), data);
    }
    for key in [
        "Width",
        "Height",
        "ColorSpace",
        "BitsPerComponent",
        "Decode",
        "DecodeParms",
        "Mask",
        "ImageMask",
    ] {
        assert_eq!(
            stream.dict.get(key.as_bytes()).ok(),
            dict.get(key.as_bytes()).ok(),
            "{key}"
        );
    }
}

fn new_doc() -> Document {
    Document::with_version("1.5")
}

/// Adds an ICC profile stream whose header names `signature` as its data space.
fn icc_space(doc: &mut Document, n: i64, signature: &[u8; 4]) -> Object {
    let mut profile = vec![0u8; 128];
    profile[16..20].copy_from_slice(signature);
    let id = doc.add_object(Stream::new(
        dictionary! { "N" => n, "Filter" => "FlateDecode" },
        flate(&profile),
    ));
    Object::Array(vec![name("ICCBased"), id.into()])
}

#[test]
fn rgb_images_keep_their_colours() {
    let rgb = photo(320, 200, 3);
    let flat = || {
        with(
            image_dict(320, 200, name("DeviceRGB")),
            "Filter",
            name("FlateDecode"),
        )
    };
    assert_reencoded(new_doc(), flat(), flate(&rgb), &rgb, 3);

    let source = jpeg(&rgb, 320, 200, ExtendedColorType::Rgb8);
    let dct = with(
        image_dict(320, 200, name("DeviceRGB")),
        "Filter",
        name("DCTDecode"),
    );
    assert_reencoded(new_doc(), dct, source, &rgb, 3);

    // No filter at all.
    assert_reencoded(
        new_doc(),
        image_dict(320, 200, name("DeviceRGB")),
        rgb.clone(),
        &rgb,
        3,
    );

    let explicit_default = with(
        flat(),
        "Decode",
        vec![
            0.into(),
            1.into(),
            0.into(),
            Object::Real(1.0),
            0.into(),
            1.into(),
        ]
        .into(),
    );
    assert_reencoded(new_doc(), explicit_default, flate(&rgb), &rgb, 3);
}

#[test]
fn grey_images_become_one_component_jpegs() {
    let grey = photo(320, 200, 1);
    let flat = with(
        image_dict(320, 200, name("DeviceGray")),
        "Filter",
        name("FlateDecode"),
    );
    assert_reencoded(new_doc(), flat, flate(&grey), &grey, 1);

    let source = jpeg(&grey, 320, 200, ExtendedColorType::L8);
    let dct = with(
        image_dict(320, 200, name("DeviceGray")),
        "Filter",
        name("DCTDecode"),
    );
    assert_reencoded(new_doc(), dct, source, &grey, 1);
}

#[test]
fn calibrated_and_icc_spaces_are_kept() {
    let rgb = photo(200, 120, 3);
    let grey = photo(200, 120, 1);
    let white =
        || dictionary! { "WhitePoint" => vec![Object::Real(0.95), 1.into(), Object::Real(1.09)] };

    for (space, n, pixels, signature) in [
        ("CalRGB", 3i64, &rgb, b"RGB "),
        ("CalGray", 1, &grey, b"GRAY"),
    ] {
        let cal = Object::Array(vec![name(space), white().into()]);
        let dict = with(image_dict(200, 120, cal), "Filter", name("FlateDecode"));
        assert_reencoded(new_doc(), dict, flate(pixels), pixels, n as usize);

        let mut doc = new_doc();
        let icc = icc_space(&mut doc, n, signature);
        // Behind an indirect reference, as most producers write it.
        let icc = Object::Reference(doc.add_object(icc));
        let dict = with(image_dict(200, 120, icc), "Filter", name("FlateDecode"));
        assert_reencoded(doc, dict, flate(pixels), pixels, n as usize);
    }
}

#[test]
fn predictors_and_filter_chains_are_decoded() {
    let (w, h) = (160usize, 100usize);
    let rgb = photo(w as u32, h as u32, 3);
    let parms = |predictor: i64| {
        dictionary! { "Predictor" => predictor, "Colors" => 3, "Columns" => w as i64, "BitsPerComponent" => 8 }
    };

    // PNG "Sub" rows and TIFF horizontal differencing.
    let mut png = Vec::new();
    let mut tiff = Vec::new();
    for row in rgb.chunks(w * 3) {
        png.push(1);
        for (i, &v) in row.iter().enumerate() {
            let delta = v.wrapping_sub(if i >= 3 { row[i - 3] } else { 0 });
            png.push(delta);
            tiff.push(delta);
        }
    }
    for (predictor, data) in [(15, &png), (2, &tiff)] {
        let dict = with(
            image_dict(w as u32, h as u32, name("DeviceRGB")),
            "Filter",
            name("FlateDecode"),
        );
        let dict = with(dict, "DecodeParms", parms(predictor).into());
        assert_reencoded(new_doc(), dict, flate(data), &rgb, 3);
    }

    // [FlateDecode DCTDecode] with a parameter array.
    let chain = with(
        image_dict(w as u32, h as u32, name("DeviceRGB")),
        "Filter",
        vec![name("FlateDecode"), name("DCTDecode")].into(),
    );
    let chain = with(
        chain,
        "DecodeParms",
        vec![Object::Null, Object::Null].into(),
    );
    let source = flate(&jpeg(&rgb, w as u32, h as u32, ExtendedColorType::Rgb8));
    assert_reencoded(new_doc(), chain, source, &rgb, 3);

    // [FlateDecode FlateDecode] where only the inner stage has a predictor.
    let double = with(
        image_dict(w as u32, h as u32, name("DeviceRGB")),
        "Filter",
        vec![name("FlateDecode"), name("FlateDecode")].into(),
    );
    let double = with(
        double,
        "DecodeParms",
        vec![Object::Null, parms(15).into()].into(),
    );
    assert_reencoded(new_doc(), double, flate(&flate(&png)), &rgb, 3);

    // Predictor geometry that contradicts the image: hands off.
    let broken = with(
        image_dict(w as u32, h as u32, name("DeviceRGB")),
        "Filter",
        name("FlateDecode"),
    );
    let broken = with(
        broken,
        "DecodeParms",
        dictionary! { "Predictor" => 15 }.into(),
    );
    assert_untouched(new_doc(), broken, flate(&png));
}

#[test]
fn colour_spaces_a_jpeg_cannot_hold_are_untouched() {
    let (w, h) = (160u32, 100u32);
    let one = photo(w, h, 1);
    let three = photo(w, h, 3);
    let four = photo(w, h, 4);
    let flat = |space: Object| with(image_dict(w, h, space), "Filter", name("FlateDecode"));
    let function = || {
        dictionary! {
            "FunctionType" => 2, "Domain" => vec![0.into(), 1.into()], "N" => 1,
            "C0" => vec![0.into(), 0.into(), 0.into(), 0.into()],
            "C1" => vec![0.into(), 1.into(), 1.into(), 0.into()],
        }
    };

    let palette: Vec<u8> = (0..=255u8).flat_map(|i| [i, 255 - i, i / 2]).collect();
    let indexed = Object::Array(vec![
        name("Indexed"),
        name("DeviceRGB"),
        255.into(),
        Object::String(palette, lopdf::StringFormat::Hexadecimal),
    ]);
    assert_untouched(new_doc(), flat(indexed), flate(&one));

    assert_untouched(new_doc(), flat(name("DeviceCMYK")), flate(&four));
    let mut doc = new_doc();
    let icc_cmyk = icc_space(&mut doc, 4, b"CMYK");
    assert_untouched(doc, flat(icc_cmyk), flate(&four));

    let separation = Object::Array(vec![
        name("Separation"),
        name("Spot"),
        name("DeviceCMYK"),
        function().into(),
    ]);
    assert_untouched(new_doc(), flat(separation), flate(&one));
    let device_n = Object::Array(vec![
        name("DeviceN"),
        vec![name("A"), name("B"), name("C")].into(),
        name("DeviceCMYK"),
        function().into(),
    ]);
    assert_untouched(new_doc(), flat(device_n), flate(&three));

    let white = vec![Object::Real(0.96), 1.into(), Object::Real(0.82)];
    let lab = Object::Array(vec![
        name("Lab"),
        dictionary! { "WhitePoint" => white }.into(),
    ]);
    assert_untouched(new_doc(), flat(lab), flate(&three));
    // Three ICC components do not have to be RGB.
    let mut doc = new_doc();
    let icc_lab = icc_space(&mut doc, 3, b"Lab ");
    assert_untouched(doc, flat(icc_lab), flate(&three));
}

#[test]
fn unusual_sample_layouts_are_untouched() {
    let (w, h) = (160u32, 100u32);
    let grey = photo(w, h, 1);
    let rgb = photo(w, h, 3);
    let flat = |space: &str| with(image_dict(w, h, name(space)), "Filter", name("FlateDecode"));

    let inverted = with(
        flat("DeviceGray"),
        "Decode",
        vec![1.into(), 0.into()].into(),
    );
    assert_untouched(new_doc(), inverted, flate(&grey));

    let color_key: Vec<Object> = [250, 255, 250, 255, 250, 255].map(Object::Integer).to_vec();
    assert_untouched(
        new_doc(),
        with(flat("DeviceRGB"), "Mask", color_key.into()),
        flate(&rgb),
    );

    let sixteen = with(flat("DeviceGray"), "BitsPerComponent", 16.into());
    assert_untouched(new_doc(), sixteen, flate(&photo(w, h, 2)));
    let four_bit = with(flat("DeviceGray"), "BitsPerComponent", 4.into());
    assert_untouched(new_doc(), four_bit, flate(&grey[..(w * h / 2) as usize]));

    let mut stencil = flat("DeviceGray");
    stencil.remove(b"ColorSpace");
    let stencil = with(
        with(stencil, "ImageMask", true.into()),
        "BitsPerComponent",
        1.into(),
    );
    assert_untouched(new_doc(), stencil, flate(&grey[..(w * h / 8) as usize]));

    for filter in [
        "JPXDecode",
        "CCITTFaxDecode",
        "JBIG2Decode",
        "RunLengthDecode",
    ] {
        let dict = with(image_dict(w, h, name("DeviceGray")), "Filter", name(filter));
        assert_untouched(new_doc(), dict, grey.clone());
    }
}

#[test]
fn jpegs_that_disagree_with_the_dictionary_are_untouched() {
    let (w, h) = (160u32, 100u32);
    let rgb = photo(w, h, 3);
    let grey_jpeg = jpeg(&photo(w, h, 1), w, h, ExtendedColorType::L8);
    let rgb_jpeg = jpeg(&rgb, w, h, ExtendedColorType::Rgb8);
    let dct = |w: u32, h: u32, space: &str| {
        with(image_dict(w, h, name(space)), "Filter", name("DCTDecode"))
    };

    assert_untouched(new_doc(), dct(w, h, "DeviceRGB"), grey_jpeg);
    assert_untouched(new_doc(), dct(w, h, "DeviceGray"), rgb_jpeg.clone());
    assert_untouched(new_doc(), dct(w / 2, h, "DeviceRGB"), rgb_jpeg.clone());
    // Samples stored as plain RGB although the JPEG carries no marker saying so.
    let raw_rgb = with(
        dct(w, h, "DeviceRGB"),
        "DecodeParms",
        dictionary! { "ColorTransform" => 0 }.into(),
    );
    assert_untouched(new_doc(), raw_rgb, rgb_jpeg);

    // Four-component frame (CMYK), once with the usual inverting /Decode.
    let mut cmyk = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 20, 8, 0, h as u8, 0, w as u8, 4];
    cmyk.extend([1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4, 0x11, 0]);
    cmyk.extend(photo(w, h, 1));
    assert_untouched(new_doc(), dct(w, h, "DeviceCMYK"), cmyk.clone());
    let inverted: Vec<Object> = [1, 0, 1, 0, 1, 0, 1, 0].map(Object::Integer).to_vec();
    assert_untouched(
        new_doc(),
        with(dct(w, h, "DeviceCMYK"), "Decode", inverted.into()),
        cmyk,
    );
}

#[test]
fn soft_masks_stay_grey_and_matte_pairs_are_untouched() {
    let (w, h) = (320u32, 200u32);
    let rgb = photo(w, h, 3);
    let alpha = photo(w, h, 1);
    let mask_dict = || {
        with(
            image_dict(w, h, name("DeviceGray")),
            "Filter",
            name("FlateDecode"),
        )
    };
    let color_dict = || {
        with(
            image_dict(w, h, name("DeviceRGB")),
            "Filter",
            name("FlateDecode"),
        )
    };

    let mut doc = new_doc();
    let mask = doc.add_object(Stream::new(mask_dict(), flate(&alpha)));
    let id = doc.add_object(Stream::new(
        with(color_dict(), "SMask", mask.into()),
        flate(&rgb),
    ));
    let out = save_and_compress(doc, &[id], "maximum");
    let stream = image_stream(&out, 1);
    let (n, _, _, pixels) = decode_result(stream);
    assert_eq!(n, 3);
    assert!(mean_error(&rgb, &pixels) < 5.0);
    let mask = soft_mask(&out, stream);
    let (n, _, _, pixels) = decode_result(mask);
    assert_eq!(n, 1);
    assert_eq!(mask.dict.get(b"ColorSpace").unwrap(), &name("DeviceGray"));
    let error = mean_error(&alpha, &pixels);
    assert!(error < 2.5, "alpha error {error:.2}");

    let mut doc = new_doc();
    let matte = with(
        mask_dict(),
        "Matte",
        vec![0.into(), 0.into(), 0.into()].into(),
    );
    let mask = doc.add_object(Stream::new(matte, flate(&alpha)));
    let id = doc.add_object(Stream::new(
        with(color_dict(), "SMask", mask.into()),
        flate(&rgb),
    ));
    let out = save_and_compress(doc, &[id], "maximum");
    let stream = image_stream(&out, 1);
    assert_eq!(stream.content, flate(&rgb));
    assert_eq!(soft_mask(&out, stream).content, flate(&alpha));
}

#[test]
fn streams_never_grow() {
    // Already tighter than anything we would write.
    let rgb = photo(160, 100, 3);
    let mut tight = Vec::new();
    JpegEncoder::new_with_quality(&mut tight, 10)
        .encode(&rgb, 160, 100, ExtendedColorType::Rgb8)
        .unwrap();
    let dict = with(
        image_dict(160, 100, name("DeviceRGB")),
        "Filter",
        name("DCTDecode"),
    );
    assert_untouched(new_doc(), dict, tight);

    // Unfiltered flat colour: Flate beats JPEG by far and is lossless.
    let flat = [200u8, 30, 30].repeat(400 * 300);
    let mut doc = new_doc();
    let id = doc.add_object(Stream::new(
        image_dict(400, 300, name("DeviceRGB")),
        flat.clone(),
    ));
    let out = save_and_compress(doc, &[id], "maximum");
    let stream = image_stream(&out, 1);
    assert_eq!(stream.filters().unwrap(), [b"FlateDecode"]);
    assert!(stream.content.len() < 2_000);
    assert_eq!(stream.decompressed_content().unwrap(), flat);
}

#[test]
fn large_photos_shrink_a_lot_and_parallel_results_do_not_mix() {
    const COUNT: u32 = 12;
    let mut doc = new_doc();
    let base = photo(2000, 1200, 3);
    let mut ids = Vec::new();
    let mut before = 0;
    for i in 0..COUNT {
        // A distinct solid patch identifies each image after compression.
        let mut pixels = base.clone();
        for row in pixels.chunks_mut(2000 * 3).take(400) {
            row[..400 * 3].fill((i * 20) as u8);
        }
        let data = flate(&pixels);
        before += data.len();
        let dict = with(
            image_dict(2000, 1200, name("DeviceRGB")),
            "Filter",
            name("FlateDecode"),
        );
        ids.push(doc.add_object(Stream::new(dict, data)));
    }
    let out = save_and_compress(doc, &ids, "balanced");

    let mut after = 0;
    for i in 0..COUNT {
        let stream = image_stream(&out, i + 1);
        after += stream.content.len();
        let (n, w, h, pixels) = decode_result(stream);
        assert_eq!((n, w, h), (3, 1600, 960));
        let probe = pixels[(100 * w as usize + 100) * 3];
        assert!(probe.abs_diff((i * 20) as u8) <= 3, "image {i}: {probe}");
        // Resizing keeps the picture in place: compare against point samples of the source.
        let (x, y) = (1200usize, 700usize);
        let source = &base[(y * 5 / 4 * 2000 + x * 5 / 4) * 3..][..3];
        let result = &pixels[(y * w as usize + x) * 3..][..3];
        assert!(
            mean_error(source, result) < 12.0,
            "{source:?} vs {result:?}"
        );
    }
    assert!(after * 10 < before, "{before} -> {after}");
}
