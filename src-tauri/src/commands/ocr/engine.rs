//! Text recognition through the OCR engine built into Windows
//! (`Windows.Media.Ocr`), called directly via WinRT.
//!
//! Input is an 8-bit grayscale raster held in memory. Output is geometry in
//! that raster's own pixel space, already corrected for the skew the engine
//! reports, so callers never need to know how the raster was split up.

use crate::error::PdfError;
use serde::Serialize;

/// Grayscale page raster, one byte per pixel, rows tightly packed.
pub struct GrayPage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl GrayPage {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Result<Self, PdfError> {
        let expected = u64::from(width) * u64::from(height);
        if expected == 0 || pixels.len() as u64 != expected {
            return Err(PdfError::Custom(
                "OCR için gönderilen sayfa görüntüsü geçersiz.".into(),
            ));
        }
        Ok(Self { width, height, pixels })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }
}

/// A recognised word: `(x, y)` is where its baseline starts, in raster pixels.
#[derive(Debug, Clone)]
pub struct PlacedWord {
    pub text: String,
    pub x: f64,
    pub y: f64,
    /// Length along the baseline.
    pub width: f64,
}

/// Words sharing one text line, in reading order.
#[derive(Debug, Clone)]
pub struct PlacedLine {
    pub words: Vec<PlacedWord>,
    /// Estimated font size in pixels.
    pub font_size: f64,
    /// Clockwise slope of the baseline, in radians.
    pub angle: f64,
}

impl PlacedLine {
    pub fn text(&self) -> String {
        let mut out = String::new();
        for word in &self.words {
            if needs_space(&out, &word.text) {
                out.push(' ');
            }
            out.push_str(&word.text);
        }
        out
    }
}

/// Everything recognised on one page raster.
#[derive(Debug, Clone, Default)]
pub struct RecognisedPage {
    pub width: f64,
    pub height: f64,
    pub lines: Vec<PlacedLine>,
}

impl RecognisedPage {
    pub fn text(&self) -> String {
        let lines: Vec<String> = self.lines.iter().map(PlacedLine::text).collect();
        lines.join("\n")
    }

    pub fn word_count(&self) -> usize {
        self.lines.iter().map(|l| l.words.len()).sum()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrLanguage {
    /// BCP-47 tag, e.g. `tr` or `en-US`.
    pub tag: String,
    /// Name in the user's display language.
    pub name: String,
}

/// Chinese and Japanese are written without spaces, although the engine
/// returns their characters as separate "words".
fn is_unspaced_script(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x30FF | 0x31F0..=0x31FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// Whether a space belongs between `before` and `next`.
pub fn needs_space(before: &str, next: &str) -> bool {
    match (before.chars().last(), next.chars().next()) {
        (Some(a), Some(b)) => !(is_unspaced_script(a) && is_unspaced_script(b)),
        _ => false,
    }
}

/// Windows only installs the recognisers of languages the user added, so the
/// list may well be empty.
pub fn available_languages() -> Result<Vec<OcrLanguage>, PdfError> {
    winrt::available_languages()
}

/// A recogniser bound to one language.
pub struct Recogniser {
    inner: winrt::Engine,
    language: String,
}

impl Recogniser {
    pub fn new(language: &str) -> Result<Self, PdfError> {
        let valid = !language.is_empty()
            && language.len() <= 32
            && language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !valid {
            return Err(PdfError::Custom("Geçersiz OCR dil kodu.".into()));
        }
        Ok(Self {
            inner: winrt::Engine::new(language)?,
            language: language.to_string(),
        })
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn recognise(&self, page: GrayPage) -> Result<RecognisedPage, PdfError> {
        let limit = winrt::max_image_dimension()?;
        self.recognise_with_limit(page, limit)
    }

    /// As [`Self::recognise`], with an explicit cap on the image side length.
    /// Older Windows 10 builds stop at 2600 px, Windows 11 accepts 10000.
    pub fn recognise_with_limit(&self, page: GrayPage, limit: u32) -> Result<RecognisedPage, PdfError> {
        let (full_width, full_height) = (f64::from(page.width), f64::from(page.height));

        // Shrink only as far as needed to fit the width: cutting a text line in
        // two would lose words, whereas a tall page can be read in bands.
        let page = shrink_to_width(page, limit);
        let scale_x = full_width / f64::from(page.width);
        let scale_y = full_height / f64::from(page.height);
        let scale = (scale_x + scale_y) / 2.0;

        let mut lines: Vec<PlacedLine> = Vec::new();
        for band in bands(page.height, limit) {
            let start = band.top as usize * page.width as usize;
            let end = band.bottom as usize * page.width as usize;
            let found = self
                .inner
                .recognise(page.width, band.bottom - band.top, &page.pixels[start..end])?;
            for mut line in place_lines(found) {
                for word in &mut line.words {
                    word.y += f64::from(band.top);
                }
                // Lines in the overlap are seen by both bands; the one whose
                // middle is closer owns it, and near-ties are de-duplicated.
                let middle = line_middle(&line);
                let slack = line.font_size;
                if middle < band.owns_from - slack || middle > band.owns_to + slack {
                    continue;
                }
                if lines.iter().any(|seen| is_same_line(seen, &line)) {
                    continue;
                }
                lines.push(line);
            }
        }

        for line in &mut lines {
            line.font_size *= scale;
            for word in &mut line.words {
                word.x *= scale_x;
                word.y *= scale_y;
                word.width *= scale_x;
            }
        }
        Ok(RecognisedPage { width: full_width, height: full_height, lines })
    }
}

// ---------------------------------------------------------------------------
// Fitting the page to the engine's size limit
// ---------------------------------------------------------------------------

/// Pixel rows two neighbouring bands share, so that a line cut by the edge of
/// one band is whole in the other. About 3 cm at 300 DPI.
const BAND_OVERLAP: u32 = 360;

struct Band {
    top: u32,
    bottom: u32,
    owns_from: f64,
    owns_to: f64,
}

fn bands(height: u32, limit: u32) -> Vec<Band> {
    if height <= limit {
        return vec![Band { top: 0, bottom: height, owns_from: f64::MIN, owns_to: f64::MAX }];
    }
    let overlap = BAND_OVERLAP.min(limit / 3);
    let step = limit - overlap;
    let count = (height - overlap).div_ceil(step);
    (0..count)
        .map(|i| {
            let top = (i * step).min(height - limit);
            let bottom = top + limit;
            let first = i == 0;
            let last = i + 1 == count;
            // The previous band ends at `(i - 1) * step + limit`.
            let previous_bottom = if first { 0 } else { (i - 1) * step + limit };
            let next_top = ((i + 1) * step).min(height - limit);
            Band {
                top,
                bottom,
                owns_from: if first { f64::MIN } else { f64::from(top + previous_bottom) / 2.0 },
                owns_to: if last { f64::MAX } else { f64::from(next_top + bottom) / 2.0 },
            }
        })
        .collect()
}

fn shrink_to_width(page: GrayPage, limit: u32) -> GrayPage {
    if page.width <= limit {
        return page;
    }
    let height = (u64::from(page.height) * u64::from(limit) / u64::from(page.width)).max(1) as u32;
    let Some(source) = image::GrayImage::from_raw(page.width, page.height, page.pixels) else {
        unreachable!("GrayPage::new checked the buffer length");
    };
    let small = image::imageops::resize(&source, limit, height, image::imageops::FilterType::Triangle);
    GrayPage { width: limit, height, pixels: small.into_raw() }
}

fn line_middle(line: &PlacedLine) -> f64 {
    let baseline = line.words.iter().map(|w| w.y).sum::<f64>() / line.words.len().max(1) as f64;
    baseline - line.font_size * 0.3
}

fn is_same_line(a: &PlacedLine, b: &PlacedLine) -> bool {
    let size = a.font_size.min(b.font_size);
    if (line_middle(a) - line_middle(b)).abs() > size * 0.5 {
        return false;
    }
    let span = |l: &PlacedLine| {
        let from = l.words.iter().map(|w| w.x).fold(f64::MAX, f64::min);
        let to = l.words.iter().map(|w| w.x + w.width).fold(f64::MIN, f64::max);
        (from, to)
    };
    let ((a0, a1), (b0, b1)) = (span(a), span(b));
    let shared = a1.min(b1) - a0.max(b0);
    shared > (a1 - a0).min(b1 - b0) * 0.5
}

// ---------------------------------------------------------------------------
// From ink boxes to baselines
// ---------------------------------------------------------------------------

/// What the engine reports: ink boxes in a frame where the text is level.
pub(super) struct RawResult {
    /// Clockwise text slope in degrees, about the image centre.
    pub angle_degrees: f64,
    pub centre: (f64, f64),
    pub lines: Vec<Vec<RawWord>>,
}

pub(super) struct RawWord {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Height above and depth below the baseline of a word's ink, in font sizes.
/// Typical proportions of the fonts documents are set in; only the *shape* of
/// the word matters here, so an approximation is good enough.
fn ink_extent(text: &str) -> (f64, f64) {
    let (mut above, mut below) = (0.0_f64, 0.0_f64);
    for c in text.chars() {
        let (a, b) = match c {
            'Ç' | 'Ş' => (0.72, 0.21),
            'Ö' | 'Ü' | 'İ' | 'Ğ' | 'Â' | 'Î' | 'Û' | 'Ä' | 'É' | 'È' | 'Ê' => (0.90, 0.0),
            'ç' | 'ş' => (0.53, 0.21),
            'ğ' => (0.72, 0.21),
            'ö' | 'ü' | 'i' | 'â' | 'î' | 'û' | 'ä' | 'é' | 'è' | 'ê' => (0.71, 0.0),
            'g' | 'p' | 'q' | 'y' => (0.53, 0.21),
            'j' => (0.71, 0.21),
            'Q' => (0.72, 0.12),
            'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 'ß' => (0.73, 0.0),
            't' => (0.66, 0.0),
            '(' | ')' | '[' | ']' | '{' | '}' | '|' | '/' | '\\' => (0.73, 0.19),
            ',' | ';' => (if c == ',' { 0.11 } else { 0.53 }, 0.14),
            '.' | '…' => (0.11, 0.0),
            ':' => (0.53, 0.0),
            '_' => (0.0, 0.13),
            '-' | '–' | '—' | '~' => (0.33, 0.0),
            '\'' | '"' | '“' | '”' | '‘' | '’' | '°' | '*' => (0.73, 0.0),
            '@' | '$' | '§' => (0.75, 0.18),
            c if is_unspaced_script(c) => (0.85, 0.10),
            c if c.is_lowercase() => (0.53, 0.0),
            _ => (0.72, 0.0),
        };
        above = above.max(a);
        below = below.max(b);
    }
    (above, below)
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Works out font size and baseline per line and maps everything back from
/// the engine's level frame to the raster as it was handed in.
fn place_lines(raw: RawResult) -> Vec<PlacedLine> {
    let angle = raw.angle_degrees.to_radians();
    let (sin, cos) = angle.sin_cos();
    let (cx, cy) = raw.centre;
    let to_raster = |x: f64, y: f64| {
        let (dx, dy) = (x - cx, y - cy);
        (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
    };

    raw.lines
        .into_iter()
        .filter_map(|words| {
            let words: Vec<RawWord> = words
                .into_iter()
                .filter(|w| !w.text.trim().is_empty() && w.width > 0.0 && w.height > 0.0)
                .collect();
            if words.is_empty() {
                return None;
            }

            // Lone punctuation says little about the size; ignore it if possible.
            let sized = |w: &&RawWord| {
                let (above, below) = ink_extent(&w.text);
                above + below >= 0.5
            };
            let mut sizes: Vec<f64> = words
                .iter()
                .filter(sized)
                .map(|w| {
                    let (above, below) = ink_extent(&w.text);
                    w.height / (above + below)
                })
                .collect();
            if sizes.is_empty() {
                sizes = words.iter().map(|w| w.height).collect();
            }
            let font_size = median(&mut sizes).max(1.0);

            let own_baseline =
                |w: &RawWord| w.y + w.height - ink_extent(&w.text).1 * font_size;
            let mut baselines: Vec<f64> = words.iter().filter(sized).map(own_baseline).collect();
            if baselines.is_empty() {
                baselines = words.iter().map(own_baseline).collect();
            }
            let shared = median(&mut baselines);

            let placed = words
                .into_iter()
                .map(|w| {
                    // One baseline per line keeps selections tidy, unless a word
                    // clearly sits elsewhere (superscripts, merged table cells).
                    let own = own_baseline(&w);
                    let level = if (own - shared).abs() <= font_size * 0.3 { shared } else { own };
                    let (x, y) = to_raster(w.x, level);
                    PlacedWord { text: w.text, x, y, width: w.width }
                })
                .collect();
            Some(PlacedLine { words: placed, font_size, angle })
        })
        .collect()
}

// ---------------------------------------------------------------------------
// WinRT
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod winrt {
    use super::{OcrLanguage, PdfError, RawResult, RawWord};
    use windows::core::HSTRING;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    /// The engine rejects images smaller than 40 px on a side.
    const MIN_SIDE: u32 = 64;

    fn failed(e: windows::core::Error) -> PdfError {
        PdfError::Custom(format!("Windows metin tanıma motoru hata verdi: {}", e.message()))
    }

    pub fn max_image_dimension() -> Result<u32, PdfError> {
        OcrEngine::MaxImageDimension().map_err(failed)
    }

    pub fn available_languages() -> Result<Vec<OcrLanguage>, PdfError> {
        let list = OcrEngine::AvailableRecognizerLanguages().map_err(failed)?;
        let mut out = Vec::new();
        for language in list {
            out.push(OcrLanguage {
                tag: language.LanguageTag().map_err(failed)?.to_string_lossy(),
                name: language.DisplayName().map_err(failed)?.to_string_lossy(),
            });
        }
        Ok(out)
    }

    pub struct Engine(OcrEngine);

    impl Engine {
        pub fn new(tag: &str) -> Result<Self, PdfError> {
            // Creation also "fails" when the recogniser is simply not there.
            let missing = |_| {
                PdfError::Custom(format!(
                    "\"{tag}\" dili için metin tanıma bileşeni bu bilgisayarda yüklü değil."
                ))
            };
            let language = Language::CreateLanguage(&HSTRING::from(tag)).map_err(missing)?;
            if !OcrEngine::IsLanguageSupported(&language).map_err(failed)? {
                return Err(missing(windows::core::Error::empty()));
            }
            OcrEngine::TryCreateFromLanguage(&language).map(Self).map_err(missing)
        }

        pub fn recognise(&self, width: u32, height: u32, pixels: &[u8]) -> Result<RawResult, PdfError> {
            let padded;
            let (w, h, data) = if width < MIN_SIDE || height < MIN_SIDE {
                let (w, h) = (width.max(MIN_SIDE), height.max(MIN_SIDE));
                let mut canvas = vec![0xFF_u8; w as usize * h as usize];
                for (y, row) in pixels.chunks_exact(width as usize).enumerate() {
                    let at = y * w as usize;
                    canvas[at..at + row.len()].copy_from_slice(row);
                }
                padded = canvas;
                (w, h, padded.as_slice())
            } else {
                (width, height, pixels)
            };
            self.run(w, h, data).map_err(failed)
        }

        fn run(&self, width: u32, height: u32, pixels: &[u8]) -> windows::core::Result<RawResult> {
            let writer = DataWriter::new()?;
            writer.WriteBytes(pixels)?;
            let buffer = writer.DetachBuffer()?;
            let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
                &buffer,
                BitmapPixelFormat::Gray8,
                width as i32,
                height as i32,
            )?;
            drop(buffer);
            let result = self.0.RecognizeAsync(&bitmap)?.get()?;
            bitmap.Close()?;

            // Null when the engine could not tell; treat that as level text.
            let angle_degrees = result.TextAngle().and_then(|a| a.Value()).unwrap_or(0.0);
            let mut lines = Vec::new();
            for line in result.Lines()? {
                let mut words = Vec::new();
                for word in line.Words()? {
                    let rect = word.BoundingRect()?;
                    words.push(RawWord {
                        text: word.Text()?.to_string_lossy(),
                        x: f64::from(rect.X),
                        y: f64::from(rect.Y),
                        width: f64::from(rect.Width),
                        height: f64::from(rect.Height),
                    });
                }
                lines.push(words);
            }
            Ok(RawResult {
                angle_degrees,
                centre: (f64::from(width) / 2.0, f64::from(height) / 2.0),
                lines,
            })
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod winrt {
    use super::{OcrLanguage, PdfError, RawResult};

    fn unsupported() -> PdfError {
        PdfError::Custom("Metin tanıma yalnızca Windows'ta kullanılabilir.".into())
    }

    pub fn max_image_dimension() -> Result<u32, PdfError> {
        Err(unsupported())
    }

    pub fn available_languages() -> Result<Vec<OcrLanguage>, PdfError> {
        Ok(Vec::new())
    }

    pub struct Engine;

    impl Engine {
        pub fn new(_tag: &str) -> Result<Self, PdfError> {
            Err(unsupported())
        }

        pub fn recognise(&self, _: u32, _: u32, _: &[u8]) -> Result<RawResult, PdfError> {
            Err(unsupported())
        }
    }
}
