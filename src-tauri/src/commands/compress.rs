use crate::error::PdfError;
use crate::load::load_pdf;
use crate::pdfutil::prune_unreachable;
use crate::types::CompressResult;
use flate2::{write::ZlibEncoder, Compression};
use image::DynamicImage;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::borrow::Cow;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

/// Compression with level support:
/// - "lossless": deflates uncompressed streams, removes dead objects & metadata (zero quality loss)
/// - "balanced": lossless + downsamples images to max 1600px with 75% JPEG quality (ideal for screen & email)
/// - "maximum": lossless + downsamples images to max 1000px with 50% JPEG quality (maximum size savings)
///
/// Only 8-bit RGB and greyscale images are re-encoded; see [`optimize_images`].
#[tauri::command]
pub async fn compress_pdf(
    input: String,
    output: String,
    level: Option<String>,
) -> Result<CompressResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        compress_document(
            Path::new(&input),
            Path::new(&output),
            level.as_deref().unwrap_or("lossless"),
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn compress_document(input: &Path, output: &Path, level: &str) -> Result<CompressResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let before_bytes = std::fs::metadata(input)?.len();

    let mut doc = load_pdf(input)?;

    // Strip metadata: document Info dict and XMP Metadata stream reference.
    doc.trailer.remove(b"Info");
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.remove(b"Metadata");
    }

    doc.delete_zero_length_streams();
    prune_unreachable(&mut doc);

    // If level is "balanced" or "maximum", compress/downscale embedded images
    if level == "balanced" || level == "maximum" {
        let (max_dim, quality) = if level == "maximum" {
            (1000u32, 50u8)
        } else {
            (1600u32, 75u8)
        };
        optimize_images(&mut doc, max_dim, quality);
    }

    doc.compress();

    // Unique temporary path to check resulting file size before committing to destination
    let temp_path = std::env::temp_dir().join(format!(
        "pdfkit_cmp_{}_{}.pdf",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));

    doc.save(&temp_path)?;
    drop(doc);

    let after_bytes = std::fs::metadata(&temp_path)?.len();

    // Safety Guard:
    // If the re-encoded document is not strictly smaller than the original,
    // do not create/overwrite the destination file. Clean up temp and return already_optimized.
    if after_bytes >= before_bytes {
        let _ = std::fs::remove_file(&temp_path);
        return Ok(CompressResult {
            output: String::new(),
            before_bytes,
            after_bytes,
            already_optimized: true,
        });
    }

    // Move or copy temp file to final destination
    if let Err(_) = std::fs::rename(&temp_path, output) {
        std::fs::copy(&temp_path, output)?;
        let _ = std::fs::remove_file(&temp_path);
    }

    let result = CompressResult {
        output: output.to_string_lossy().into_owned(),
        before_bytes,
        after_bytes,
        already_optimized: false,
    };
    Ok(result)
}

/// Decoded pixels allowed in memory at once, summed over all workers.
const MEMORY_BUDGET: u64 = 512 * 1024 * 1024;
/// Images whose decoded form is larger than this are left alone.
const MAX_DECODED_BYTES: u64 = 1024 * 1024 * 1024;
/// JPEG ringing in an alpha channel shows up as halos, so soft masks get a floor.
const SOFT_MASK_MIN_QUALITY: u8 = 90;

/// Sample layouts that survive a JPEG round trip without touching /ColorSpace.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Samples {
    Gray,
    Rgb,
}

impl Samples {
    fn components(self) -> usize {
        match self {
            Samples::Gray => 1,
            Samples::Rgb => 3,
        }
    }
}

struct ImageJob {
    id: ObjectId,
    samples: Samples,
    width: u32,
    height: u32,
    quality: u8,
}

struct Reencoded {
    id: ObjectId,
    /// `None` keeps the dimensions and means `content` is a lossless Flate stream.
    jpeg_size: Option<(u32, u32)>,
    content: Vec<u8>,
}

/// Re-encodes RGB and greyscale images as (optionally downscaled) JPEG.
///
/// The sample layout is decided from the image's real /ColorSpace, which is kept
/// as is. Everything whose samples a JPEG cannot represent faithfully (Indexed,
/// CMYK, Separation, Lab, stencil and colour-key masks, custom /Decode, ...) is
/// skipped, and a stream is only replaced by a smaller one.
fn optimize_images(doc: &mut Document, max_dim: u32, quality: u8) {
    let jobs = collect_jobs(doc, quality);
    if jobs.is_empty() {
        return;
    }

    let shared: &Document = doc;
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(jobs.len());
    let next = AtomicUsize::new(0);
    let budget = MemoryBudget::default();
    let results = Mutex::new(Vec::new());

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    // Decoded pixels plus the working copy made while resizing.
                    let cost = u64::from(job.width)
                        * u64::from(job.height)
                        * job.samples.components() as u64
                        * 2;
                    let _reserved = budget.reserve(cost);
                    if let Some(done) = reencode(shared, job, max_dim) {
                        results.lock().unwrap_or_else(|e| e.into_inner()).push(done);
                    }
                }
            });
        }
    });

    for done in results.into_inner().unwrap_or_else(|e| e.into_inner()) {
        let Some(Object::Stream(stream)) = doc.objects.get_mut(&done.id) else {
            continue;
        };
        stream.dict.remove(b"DecodeParms");
        let filter: &[u8] = if done.jpeg_size.is_some() {
            b"DCTDecode"
        } else {
            b"FlateDecode"
        };
        stream.dict.set("Filter", Object::Name(filter.to_vec()));
        if let Some((width, height)) = done.jpeg_size {
            stream.dict.set("Width", Object::Integer(i64::from(width)));
            stream
                .dict
                .set("Height", Object::Integer(i64::from(height)));
            stream.dict.set("BitsPerComponent", Object::Integer(8));
        }
        stream.set_content(done.content);
    }
}

fn collect_jobs(doc: &Document, quality: u8) -> Vec<ImageJob> {
    let mut soft_masks = HashSet::new();
    let mut matte_masks = HashSet::new();
    for object in doc.objects.values() {
        let Object::Stream(stream) = object else {
            continue;
        };
        let Some(id) = stream
            .dict
            .get(b"SMask")
            .ok()
            .and_then(|m| m.as_reference().ok())
        else {
            continue;
        };
        soft_masks.insert(id);
        if matches!(doc.get_object(id), Ok(Object::Stream(mask)) if mask.dict.has(b"Matte")) {
            matte_masks.insert(id);
        }
    }

    doc.objects
        .iter()
        .filter_map(|(&id, object)| {
            let Object::Stream(stream) = object else {
                return None;
            };
            let (samples, width, height) = reencodable_layout(doc, &stream.dict)?;
            // A /Matte mask ties the parent's preblended pixels to the mask pixel by pixel.
            let parent_of_matte = stream
                .dict
                .get(b"SMask")
                .ok()
                .and_then(|m| m.as_reference().ok())
                .is_some_and(|mask| matte_masks.contains(&mask));
            if parent_of_matte || matte_masks.contains(&id) {
                return None;
            }
            let quality = if soft_masks.contains(&id) {
                quality.max(SOFT_MASK_MIN_QUALITY)
            } else {
                quality
            };
            Some(ImageJob {
                id,
                samples,
                width,
                height,
                quality,
            })
        })
        .collect()
}

/// Returns the sample layout and size when the dictionary describes an 8-bit
/// grey or RGB image whose samples map to colours the default way.
fn reencodable_layout(doc: &Document, dict: &Dictionary) -> Option<(Samples, u32, u32)> {
    let entry = |key: &[u8]| dict.get(key).ok().map(|value| resolve(doc, value));

    if !matches!(entry(b"Subtype"), Some(Object::Name(name)) if name == b"Image") {
        return None;
    }
    if matches!(entry(b"ImageMask"), Some(Object::Boolean(true))) {
        return None;
    }
    // Colour-key masks compare exact sample values, which lossy coding changes.
    if matches!(entry(b"Mask"), Some(Object::Array(_))) {
        return None;
    }
    match entry(b"BitsPerComponent") {
        Some(Object::Integer(8)) => {}
        // Optional next to DCTDecode, where the JPEG header (checked later) is decisive.
        None | Some(Object::Null) => {}
        _ => return None,
    }

    let samples = color_layout(doc, entry(b"ColorSpace")?)?;
    match entry(b"Decode") {
        None | Some(Object::Null) => {}
        Some(Object::Array(decode)) => {
            let is_default = decode.len() == samples.components() * 2
                && decode.iter().enumerate().all(|(i, value)| {
                    resolve(doc, value)
                        .as_float()
                        .is_ok_and(|v| v == (i % 2) as f32)
                });
            if !is_default {
                return None;
            }
        }
        _ => return None,
    }

    let width = u32::try_from(entry(b"Width")?.as_i64().ok()?).ok()?;
    let height = u32::try_from(entry(b"Height")?.as_i64().ok()?).ok()?;
    let decoded = u64::from(width) * u64::from(height) * samples.components() as u64;
    if decoded == 0 || decoded > MAX_DECODED_BYTES {
        return None;
    }
    Some((samples, width, height))
}

/// Maps a colour space to the JPEG layout holding the very same sample values.
fn color_layout(doc: &Document, space: &Object) -> Option<Samples> {
    let (family, params) = match space {
        Object::Name(name) => (name.as_slice(), None),
        Object::Array(items) => (
            resolve(doc, items.first()?).as_name().ok()?,
            items.get(1).map(|p| resolve(doc, p)),
        ),
        _ => return None,
    };
    match family {
        b"DeviceRGB" | b"CalRGB" => Some(Samples::Rgb),
        b"DeviceGray" | b"CalGray" => Some(Samples::Gray),
        b"ICCBased" => {
            let profile = params?.as_stream().ok()?;
            let components = resolve(doc, profile.dict.get(b"N").ok()?).as_i64().ok()?;
            let (samples, signature): (Samples, &[u8]) = match components {
                1 => (Samples::Gray, b"GRAY"),
                3 => (Samples::Rgb, b"RGB "),
                _ => return None,
            };
            // Three components can also mean Lab; the ICC header names the data space.
            let data = profile
                .get_plain_content_with_limit(64 * 1024 * 1024)
                .ok()?;
            (data.get(16..20)? == signature).then_some(samples)
        }
        _ => None,
    }
}

fn resolve<'a>(doc: &'a Document, object: &'a Object) -> &'a Object {
    doc.dereference(object).map_or(object, |(_, target)| target)
}

fn reencode(doc: &Document, job: &ImageJob, max_dim: u32) -> Option<Reencoded> {
    let stream = doc.get_object(job.id).ok()?.as_stream().ok()?;
    let image = decode_image(doc, stream, job)?;

    let image = if job.width > max_dim || job.height > max_dim {
        image.resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
    } else {
        image
    };

    // Encoding the DynamicImage itself would always produce three components.
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, job.quality)
        .encode(
            image.as_bytes(),
            image.width(),
            image.height(),
            image.color().into(),
        )
        .ok()?;
    // Never store a JPEG that disagrees with the colour space we keep.
    if JpegHeader::parse(&jpeg)?.components.len() != job.samples.components() {
        return None;
    }

    // An unfiltered stream would be deflated anyway, so that is what JPEG has to beat.
    if stream.filters().map_or(true, |f| f.is_empty()) {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&stream.content).ok()?;
        let deflated = encoder.finish().ok()?;
        if deflated.len() < stream.content.len() && deflated.len() <= jpeg.len() {
            return Some(Reencoded {
                id: job.id,
                jpeg_size: None,
                content: deflated,
            });
        }
    }

    (jpeg.len() < stream.content.len()).then(|| Reencoded {
        id: job.id,
        jpeg_size: Some((image.width(), image.height())),
        content: jpeg,
    })
}

/// Runs the filter chain and returns the pixels in the job's sample layout, or
/// `None` when any step is unsupported or contradicts the image dictionary.
fn decode_image(doc: &Document, stream: &Stream, job: &ImageJob) -> Option<DynamicImage> {
    let filters: Vec<&[u8]> = match stream.dict.get(b"Filter").ok().map(|f| resolve(doc, f)) {
        None | Some(Object::Null) => Vec::new(),
        Some(Object::Name(name)) => vec![name.as_slice()],
        Some(Object::Array(names)) => names
            .iter()
            .map(|name| resolve(doc, name).as_name().ok())
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };
    let params: Vec<Option<&Dictionary>> = match stream
        .dict
        .get(b"DecodeParms")
        .ok()
        .map(|p| resolve(doc, p))
    {
        None | Some(Object::Null) => vec![None; filters.len()],
        Some(Object::Dictionary(dict)) if filters.len() == 1 => vec![Some(dict)],
        Some(Object::Array(items)) if items.len() == filters.len() => items
            .iter()
            .map(|item| match resolve(doc, item) {
                Object::Null => Some(None),
                Object::Dictionary(dict) => Some(Some(dict)),
                _ => None,
            })
            .collect::<Option<_>>()?,
        Some(_) => return None,
    };

    let expected = job.width as usize * job.height as usize * job.samples.components();
    let limit = expected.saturating_mul(2).saturating_add(1024 * 1024);
    let mut data = Cow::Borrowed(stream.content.as_slice());
    for (index, (filter, params)) in filters.iter().zip(&params).enumerate() {
        if *filter == b"DCTDecode" {
            return (index + 1 == filters.len())
                .then(|| decode_jpeg(doc, &data, *params, job))
                .flatten();
        }
        data = Cow::Owned(decode_filter(doc, filter, *params, &data, job, limit)?);
    }

    // Raw samples need an explicit depth; only DCTDecode may omit it.
    if stream.dict.get(b"BitsPerComponent").is_err() || data.len() < expected {
        return None;
    }
    let mut pixels = data.into_owned();
    pixels.truncate(expected);
    match job.samples {
        Samples::Rgb => {
            image::RgbImage::from_raw(job.width, job.height, pixels).map(DynamicImage::ImageRgb8)
        }
        Samples::Gray => {
            image::GrayImage::from_raw(job.width, job.height, pixels).map(DynamicImage::ImageLuma8)
        }
    }
}

/// Applies one general-purpose filter, including its predictor.
fn decode_filter(
    doc: &Document,
    filter: &[u8],
    params: Option<&Dictionary>,
    data: &[u8],
    job: &ImageJob,
    limit: usize,
) -> Option<Vec<u8>> {
    if !matches!(filter, b"FlateDecode" | b"LZWDecode" | b"ASCII85Decode") {
        return None;
    }
    let mut single = Dictionary::new();
    single.set("Filter", Object::Name(filter.to_vec()));

    let mut tiff_predictor = false;
    if let Some(params) = params {
        let number = |key: &[u8], default: i64| match params.get(key) {
            Ok(value) => resolve(doc, value).as_i64().ok(),
            Err(_) => Some(default),
        };
        let predictor = number(b"Predictor", 1)?;
        if predictor != 1 {
            // lopdf trusts these values blindly, so make sure they describe this image.
            let matches_image = number(b"Colors", 1)? == job.samples.components() as i64
                && number(b"Columns", 1)? == i64::from(job.width)
                && number(b"BitsPerComponent", 8)? == 8;
            if !matches_image || !(predictor == 2 || (10..=15).contains(&predictor)) {
                return None;
            }
            tiff_predictor = predictor == 2;
        }
        let mut resolved = Dictionary::new();
        for (key, value) in params.iter() {
            resolved.set(key.clone(), resolve(doc, value).clone());
        }
        single.set("DecodeParms", Object::Dictionary(resolved));
    }

    let mut output = Stream::new(single, data.to_vec())
        .decompressed_content_with_limit(limit)
        .ok()?;
    if tiff_predictor {
        // lopdf ignores predictor 2: every sample is stored as a difference to its left neighbour.
        let components = job.samples.components();
        for row in output.chunks_mut(job.width as usize * components) {
            for i in components..row.len() {
                row[i] = row[i].wrapping_add(row[i - components]);
            }
        }
    }
    Some(output)
}

fn decode_jpeg(
    doc: &Document,
    data: &[u8],
    params: Option<&Dictionary>,
    job: &ImageJob,
) -> Option<DynamicImage> {
    let header = JpegHeader::parse(data)?;
    let size_matches =
        u32::from(header.width) == job.width && u32::from(header.height) == job.height;
    if !size_matches || header.precision != 8 || header.components.len() != job.samples.components()
    {
        return None;
    }
    if job.samples == Samples::Rgb && header.adobe_transform.is_none() {
        // Without an Adobe marker the decoder assumes YCbCr. Skip files that say otherwise.
        let color_transform = params
            .and_then(|p| p.get(b"ColorTransform").ok())
            .map(|value| resolve(doc, value).as_i64().unwrap_or(0));
        if color_transform.is_some_and(|t| t != 1) || header.components == *b"RGB" {
            return None;
        }
    }
    let image = image::load_from_memory_with_format(data, image::ImageFormat::Jpeg).ok()?;
    match (job.samples, &image) {
        (Samples::Rgb, DynamicImage::ImageRgb8(_))
        | (Samples::Gray, DynamicImage::ImageLuma8(_)) => Some(image),
        _ => None,
    }
}

/// The few JPEG header facts needed to trust a decode.
struct JpegHeader {
    width: u16,
    height: u16,
    precision: u8,
    /// Component identifiers in frame order.
    components: Vec<u8>,
    adobe_transform: Option<u8>,
}

impl JpegHeader {
    fn parse(data: &[u8]) -> Option<Self> {
        let mut pos = data.windows(2).position(|w| w == [0xFF, 0xD8])? + 2;
        let mut adobe_transform = None;
        loop {
            while *data.get(pos)? != 0xFF {
                pos += 1;
            }
            while *data.get(pos)? == 0xFF {
                pos += 1;
            }
            let marker = data[pos];
            pos += 1;
            if matches!(marker, 0x00 | 0x01 | 0xD0..=0xD8) {
                continue;
            }
            let length = usize::from(u16::from_be_bytes([*data.get(pos)?, *data.get(pos + 1)?]));
            let segment = data.get(pos + 2..pos + length)?;
            match marker {
                0xEE if segment.starts_with(b"Adobe") => adobe_transform = segment.get(11).copied(),
                // Any start-of-frame marker (DHT, JPG and DAC share the range).
                0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                    let count = usize::from(*segment.get(5)?);
                    return Some(Self {
                        precision: segment[0],
                        height: u16::from_be_bytes([segment[1], segment[2]]),
                        width: u16::from_be_bytes([segment[3], segment[4]]),
                        components: (0..count)
                            .map(|i| segment.get(6 + i * 3).copied())
                            .collect::<Option<_>>()?,
                        adobe_transform,
                    });
                }
                0xD9 | 0xDA => return None,
                _ => {}
            }
            pos += length;
        }
    }
}

/// Counting semaphore over decoded bytes; an oversized request runs on its own.
#[derive(Default)]
struct MemoryBudget {
    used: Mutex<u64>,
    released: Condvar,
}

struct Reservation<'a> {
    budget: &'a MemoryBudget,
    amount: u64,
}

impl MemoryBudget {
    fn reserve(&self, amount: u64) -> Reservation<'_> {
        let amount = amount.min(MEMORY_BUDGET);
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        while *used + amount > MEMORY_BUDGET {
            used = self.released.wait(used).unwrap_or_else(|e| e.into_inner());
        }
        *used += amount;
        Reservation {
            budget: self,
            amount,
        }
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        *self.budget.used.lock().unwrap_or_else(|e| e.into_inner()) -= self.amount;
        self.budget.released.notify_all();
    }
}
