use crate::error::PdfError;
use crate::fonts::{embed_unicode_font, system_font};
use crate::types::OpResult;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use image::codecs::jpeg::JpegDecoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat};
use lopdf::{dictionary, Dictionary, Document, Object, ObjectId, Stream};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

/// Converts images (JPEG, PNG, WebP, BMP, TIFF) into a PDF with one image per
/// page, sized 1:1 in points, and text files (TXT, CSV) into A4 pages.
///
/// JPEG bytes are embedded directly with DCTDecode (no re-encode, zero
/// quality loss); everything else is decoded and Flate-compressed.
#[tauri::command]
pub async fn images_to_pdf(inputs: Vec<String>, output: String) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let inputs: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
        images_document(&inputs, Path::new(&output))
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

#[derive(serde::Deserialize)]
struct WriteBinaryMeta {
    path: String,
}

/// Writes raw bytes to disk. Used by the PDF→image flow, where PDF.js
/// renders pages to PNG/JPG in a web worker and sends them here per page.
///
/// Request: frame with `{ path }` and one blob.
#[tauri::command]
pub async fn write_binary_file(request: tauri::ipc::Request<'_>) -> Result<(), PdfError> {
    let frame = crate::ipc::Frame::from_request(&request)?;
    tauri::async_runtime::spawn_blocking(move || {
        let meta: WriteBinaryMeta = frame.meta()?;
        write_binary(Path::new(&meta.path), frame.blob(0)?)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Writes `data` to `path` if its extension is allowed, creating the folder.
pub fn write_binary(path: &Path, data: &[u8]) -> Result<(), PdfError> {
    const ALLOWED_EXTS: &[&str] = &[
        // Visual / Image formats
        "png", "jpg", "jpeg", "webp", "bmp", "gif", "tiff", "tif",
        "psd", "heic", "raw", "cr2", "nef", "arw", "dng",
        // Document / Office formats
        "docx", "xlsx", "pptx", "txt", "csv", "rtf", "pdf",
    ];

    crate::pdfutil::validate_output_path(path, ALLOWED_EXTS)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, data)?;
    Ok(())
}

/// Decoded-or-passthrough image payload ready to become an XObject.
pub(crate) struct EmbeddedImage {
    pub stream: Stream,
    pub width: u32,
    pub height: u32,
}

fn image_error(error: impl std::fmt::Display) -> PdfError {
    PdfError::Image(error.to_string())
}

/// Builds the XObject of an image that is drawn upright.
/// JPEG is passed through untouched; other formats become FlateDecode RGB8.
pub(crate) fn build_image_xobject(bytes: &[u8]) -> Result<EmbeddedImage, PdfError> {
    if image::guess_format(bytes).map_err(image_error)? != ImageFormat::Jpeg {
        return embed_pixels(&decode(bytes)?);
    }
    if jpeg_orientation(bytes)? == Orientation::NoTransforms {
        return embed_jpeg(bytes);
    }
    let mut upright = Vec::new();
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut upright, 95);
    decode(bytes)?.to_rgb8().write_with_encoder(encoder).map_err(image_error)?;
    embed_jpeg(&upright)
}

/// Decodes a picture and turns it the way its camera held it.
fn decode(bytes: &[u8]) -> Result<DynamicImage, PdfError> {
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()?
        .into_decoder()
        .map_err(image_error)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(image_error)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn jpeg_orientation(bytes: &[u8]) -> Result<Orientation, PdfError> {
    let mut decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(image_error)?;
    Ok(decoder.orientation().unwrap_or(Orientation::NoTransforms))
}

fn image_dictionary(width: u32, height: u32, color_space: &str, filter: &str) -> Dictionary {
    dictionary! {
        "Type" => "XObject",
        "Subtype" => "Image",
        "Width" => i64::from(width),
        "Height" => i64::from(height),
        "ColorSpace" => color_space,
        "BitsPerComponent" => 8,
        "Filter" => filter,
    }
}

fn embed_jpeg(bytes: &[u8]) -> Result<EmbeddedImage, PdfError> {
    let decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(image_error)?;
    let (width, height) = decoder.dimensions();
    let (components, adobe) = jpeg_header(bytes);
    let color_space = match components {
        1 => "DeviceGray",
        4 => "DeviceCMYK",
        _ => "DeviceRGB",
    };
    let mut dict = image_dictionary(width, height, color_space, "DCTDecode");
    // Adobe programs store CMYK inverted.
    if components == 4 && adobe {
        let decode = [1, 0].repeat(4).into_iter().map(Object::Integer).collect::<Vec<_>>();
        dict.set("Decode", decode);
    }
    Ok(EmbeddedImage { stream: Stream::new(dict, bytes.to_vec()), width, height })
}

/// Number of colour components of a JPEG, and whether it has an Adobe marker.
fn jpeg_header(bytes: &[u8]) -> (u8, bool) {
    let mut adobe = false;
    let mut at = 2;
    while let Some([0xFF, marker, high, low]) = bytes.get(at..at + 4) {
        match marker {
            // Fill byte before a marker
            0xFF => {
                at += 1;
                continue;
            }
            // Start of frame; C4, C8 and CC are other segments
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                return (bytes.get(at + 9).copied().unwrap_or(3), adobe);
            }
            0xEE => adobe |= bytes[at + 4..].starts_with(b"Adobe"),
            _ => {}
        }
        at += 2 + usize::from(u16::from_be_bytes([*high, *low]));
    }
    (3, adobe)
}

/// Embeds decoded pixels losslessly; transparency is put on white.
fn embed_pixels(image: &DynamicImage) -> Result<EmbeddedImage, PdfError> {
    let (width, height) = (image.width(), image.height());
    let (color_space, pixels) = if image.color().has_alpha() {
        let on_white = |[r, g, b, a]: [u8; 4]| {
            [r, g, b].map(|c| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a)) + 127) / 255) as u8)
        };
        ("DeviceRGB", image.to_rgba8().pixels().flat_map(|pixel| on_white(pixel.0)).collect())
    } else if image.color().has_color() {
        ("DeviceRGB", image.to_rgb8().into_raw())
    } else {
        ("DeviceGray", image.to_luma8().into_raw())
    };
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&pixels)?;
    let dict = image_dictionary(width, height, color_space, "FlateDecode");
    Ok(EmbeddedImage { stream: Stream::new(dict, encoder.finish()?), width, height })
}

/// Decodes every page of a TIFF, or the first picture of a GIF, with the
/// decoders built into Windows.
fn decode_with_windows(bytes: &[u8]) -> Result<Vec<DynamicImage>, PdfError> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    let frames = || -> windows::core::Result<Vec<Option<DynamicImage>>> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.get()?;
        writer.DetachStream()?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
        let is_gif = decoder.DecoderInformation()?.CodecId()? == BitmapDecoder::GifDecoderId()?;
        let count = if is_gif { 1 } else { decoder.FrameCount()? };
        (0..count)
            .map(|index| {
                let frame = decoder.GetFrameAsync(index)?.get()?;
                let pixels = frame
                    .GetPixelDataTransformedAsync(
                        BitmapPixelFormat::Rgba8,
                        BitmapAlphaMode::Straight,
                        &BitmapTransform::new()?,
                        ExifOrientationMode::RespectExifOrientation,
                        ColorManagementMode::ColorManageToSRgb,
                    )?
                    .get()?
                    .DetachPixelData()?;
                let (width, height) = (frame.OrientedPixelWidth()?, frame.OrientedPixelHeight()?);
                Ok(image::RgbaImage::from_raw(width, height, pixels.to_vec()).map(DynamicImage::from))
            })
            .collect()
    };
    let frames: Vec<_> = frames().map_err(|e| image_error(e.message()))?.into_iter().flatten().collect();
    if frames.is_empty() {
        return Err(PdfError::Image("dosyada görüntü yok".into()));
    }
    Ok(frames)
}

/// Collects the pages of a new document.
struct PageWriter {
    doc: Document,
    pages_id: ObjectId,
    kids: Vec<Object>,
}

impl PageWriter {
    fn new() -> Self {
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        Self { doc, pages_id, kids: Vec::new() }
    }

    fn add(&mut self, width: f64, height: f64, resources: Dictionary, content: String) {
        let content = self.doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
        let page = self.doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => self.pages_id,
            "MediaBox" => vec![0.into(), 0.into(), (width as f32).into(), (height as f32).into()],
            "Resources" => resources,
            "Contents" => content,
        });
        self.kids.push(page.into());
    }

    /// Adds a page of the picture's size, one point per pixel.
    fn add_image(&mut self, image: EmbeddedImage, orientation: Orientation) {
        /// Largest page side that Acrobat accepts.
        const MAX_SIDE: f64 = 14_400.0;
        let (width, height) = (f64::from(image.width), f64::from(image.height));
        let scale = (MAX_SIDE / width.max(height)).min(1.0);
        let (w, h) = (width * scale, height * scale);
        // Where the picture's right and up direction and its lower left corner go
        let ([a, b, c, d, e, f], (page_w, page_h)) = match orientation {
            Orientation::NoTransforms => ([w, 0.0, 0.0, h, 0.0, 0.0], (w, h)),
            Orientation::FlipHorizontal => ([-w, 0.0, 0.0, h, w, 0.0], (w, h)),
            Orientation::Rotate180 => ([-w, 0.0, 0.0, -h, w, h], (w, h)),
            Orientation::FlipVertical => ([w, 0.0, 0.0, -h, 0.0, h], (w, h)),
            Orientation::Rotate90 => ([0.0, -w, h, 0.0, 0.0, w], (h, w)),
            Orientation::Rotate270 => ([0.0, w, -h, 0.0, h, 0.0], (h, w)),
            Orientation::Rotate90FlipH => ([0.0, -w, -h, 0.0, h, w], (h, w)),
            Orientation::Rotate270FlipH => ([0.0, w, h, 0.0, 0.0, 0.0], (h, w)),
        };
        let image = self.doc.add_object(image.stream);
        self.add(
            page_w,
            page_h,
            dictionary! { "XObject" => dictionary! { "Im0" => image } },
            format!("q\n{a} {b} {c} {d} {e} {f} cm\n/Im0 Do\nQ\n"),
        );
    }

    /// Adds A4 pages with the text of a TXT or CSV file.
    fn add_text(&mut self, text: &str) -> Result<(), PdfError> {
        const PAGE: (f64, f64) = (595.0, 842.0);
        const MARGIN: f64 = 56.0;
        const FONT_SIZE: f64 = 11.0;
        const LINE_HEIGHT: f64 = 15.4;
        let font = system_font()
            .ok_or_else(|| PdfError::Custom("Metin için kullanılacak yazı tipi bulunamadı.".into()))?;
        let text = text.replace('\t', "    ").replace('\u{c}', "");
        let font_id = embed_unicode_font(&mut self.doc, font, &text.chars().collect())?;
        let width = |text: &str| font.text_width(text, FONT_SIZE);
        let lines: Vec<&str> =
            text.lines().flat_map(|line| wrap_line(line, PAGE.0 - 2.0 * MARGIN, &width)).collect();
        let lines_per_page = ((PAGE.1 - 2.0 * MARGIN) / LINE_HEIGHT) as usize;
        for page in lines.chunks(lines_per_page) {
            let top = PAGE.1 - MARGIN - font.baseline_offset(FONT_SIZE);
            let mut content = format!("BT\n/F0 {FONT_SIZE} Tf\n{LINE_HEIGHT} TL\n{MARGIN} {top:.2} Td\n");
            for line in page {
                if !line.is_empty() {
                    content += &font.show_text(line);
                }
                content += " T*\n";
            }
            content += "ET\n";
            self.add(PAGE.0, PAGE.1, dictionary! { "Font" => dictionary! { "F0" => font_id } }, content);
        }
        Ok(())
    }

    fn finish(mut self) -> Document {
        let count = self.kids.len() as i64;
        let pages = dictionary! { "Type" => "Pages", "Kids" => self.kids, "Count" => count };
        self.doc.objects.insert(self.pages_id, pages.into());
        let catalog = self.doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => self.pages_id });
        self.doc.trailer.set("Root", catalog);
        self.doc
    }
}

/// Splits a line at spaces, or inside a word that alone is too long.
fn wrap_line<'a>(line: &'a str, max_width: f64, width: &impl Fn(&str) -> f64) -> Vec<&'a str> {
    let mut lines = Vec::new();
    let mut rest = line.trim_end();
    loop {
        let (mut used, mut fits, mut last_space) = (0.0, rest.len(), None);
        for (at, c) in rest.char_indices() {
            used += width(c.encode_utf8(&mut [0; 4]));
            if used > max_width && at > 0 {
                fits = at;
                break;
            }
            if c == ' ' && at > 0 {
                last_space = Some(at);
            }
        }
        if fits == rest.len() {
            lines.push(rest);
            return lines;
        }
        let end = if rest[fits..].starts_with(' ') { fits } else { last_space.unwrap_or(fits) };
        lines.push(rest[..end].trim_end());
        rest = rest[end..].trim_start();
    }
}

/// Decodes UTF-8, UTF-16 with a byte order mark, or else Windows-1254, the
/// code page of older Turkish text files.
fn decode_text(bytes: &[u8]) -> String {
    let utf16 = |convert: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|pair| convert([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => return utf16(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => return utf16(u16::from_be_bytes),
        _ => {}
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim_start_matches('\u{feff}').to_owned();
    }
    const HIGH: [char; 32] = [
        '€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', ' ', ' ', ' ', '‘', '’',
        '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', ' ', 'Ÿ',
    ];
    let decode = |byte: &u8| match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        0xD0 => 'Ğ',
        0xDD => 'İ',
        0xDE => 'Ş',
        0xF0 => 'ğ',
        0xFD => 'ı',
        0xFE => 'ş',
        _ => char::from(*byte),
    };
    bytes.iter().map(decode).collect()
}

fn images_document(inputs: &[PathBuf], output: &Path) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    if inputs.is_empty() {
        return Err(PdfError::NotEnoughInputs(1));
    }

    let mut pages = PageWriter::new();
    for input in inputs {
        add_file(&mut pages, input).map_err(|error| error.in_file(input))?;
    }
    if pages.kids.is_empty() {
        return Err(PdfError::EmptyOutput);
    }
    let total_pages = pages.kids.len() as u32;
    // NOTE: no doc.compress() here — JPEG streams must stay byte-identical.
    pages.finish().save(output)?;
    Ok(OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages,
        total_size_bytes: std::fs::metadata(output)?.len(),
    })
}

fn add_file(pages: &mut PageWriter, input: &Path) -> Result<(), PdfError> {
    let bytes = std::fs::read(input)?;
    let extension = input.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if ["txt", "csv"].contains(&extension.as_str()) {
        return pages.add_text(&decode_text(&bytes));
    }
    match image::guess_format(&bytes) {
        // Turned by the page content, so that its data stays as it is.
        Ok(ImageFormat::Jpeg) => pages.add_image(embed_jpeg(&bytes)?, jpeg_orientation(&bytes)?),
        Ok(ImageFormat::Tiff | ImageFormat::Gif) => {
            for frame in decode_with_windows(&bytes)? {
                pages.add_image(embed_pixels(&frame)?, Orientation::NoTransforms);
            }
        }
        _ => pages.add_image(embed_pixels(&decode(&bytes)?)?, Orientation::NoTransforms),
    }
    Ok(())
}
