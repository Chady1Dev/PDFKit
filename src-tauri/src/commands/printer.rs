//! Native Windows printing.
//!
//! Pages are rasterised at the printer's own resolution and handed to GDI one
//! band at a time, so memory use does not depend on page or document size.
//! There are two page sources behind the same layout code:
//!
//! * `Document`: Rust renders the PDF with the renderer built into Windows
//!   (`Windows.Data.Pdf`). The frontend only sends page numbers, options and
//!   transparent PNG overlays for pages with unsaved annotations.
//! * `Begin` / `Sheet` / `End`: fallback for files Windows cannot open. The
//!   frontend renders with pdf.js and streams the job sheet by sheet.

use crate::error::PdfError;
use crate::ipc::Frame;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Mutex, MutexGuard};
use tauri::Emitter;
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Foundation::Rect as DipRect;
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::Printing::{
    ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, OpenPrinterW,
    PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_4W,
};
use windows_sys::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows_sys::Win32::UI::WindowsAndMessaging::IDOK;

#[derive(Debug, Serialize, Deserialize)]
pub struct PrinterInfo {
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PrinterListResult {
    pub printers: Vec<PrinterInfo>,
    pub default_printer: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MarginsMm {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Orientation {
    /// Follows the first page of each sheet.
    Auto,
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizingMode {
    /// Fill the area inside the margins.
    Fit,
    /// 100 %, even if that crops the page.
    Actual,
    /// 100 %, but reduce pages that do not fit.
    Shrink,
    /// `custom_scale` percent of the real size.
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageOrder {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrintOptions {
    pub printer_name: String,
    pub doc_title: String,
    pub copies: u32,
    pub collate: bool,
    pub orientation: Orientation,
    pub margins: MarginsMm,
    pub grayscale: bool,
    pub sizing: SizingMode,
    pub custom_scale: f64,
    /// 1, 2, 4 or 6. Sizing only applies to 1; N-up always fits its cells.
    pub pages_per_sheet: u32,
    pub page_order: PageOrder,
    pub page_borders: bool,
    /// Spools into this file instead of the printer port. Not reachable over IPC.
    #[serde(skip)]
    pub output_file: Option<PathBuf>,
}

/// Annotations of one page as a transparent PNG covering the whole page.
#[derive(Debug, Deserialize)]
pub struct PageOverlay {
    pub page: u32,
    /// Travels as a blob, like all binary data of a print request.
    #[serde(skip)]
    pub png: Vec<u8>,
}

#[derive(Debug, Deserialize)]
pub struct DocumentJob {
    pub options: PrintOptions,
    /// Used when `source_bytes` is absent.
    pub source_path: String,
    /// In-memory PDF (decrypted or edited but not saved). Never written to disk.
    #[serde(skip)]
    pub source_bytes: Option<Vec<u8>>,
    /// 1-based page numbers in print order.
    pub pages: Vec<u32>,
    pub overlays: Vec<PageOverlay>,
    /// Print only the overlays, on otherwise blank pages.
    pub marks_only: bool,
}

/// A page already rasterised by the frontend.
#[derive(Debug, Deserialize)]
pub struct RasterPage {
    #[serde(skip)]
    pub png: Vec<u8>,
    pub width_pt: f64,
    pub height_pt: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintRequest {
    Document(DocumentJob),
    Begin {
        options: PrintOptions,
        pages: Vec<u32>,
    },
    Sheet {
        session: u32,
        pages: Vec<RasterPage>,
    },
    End {
        session: u32,
    },
    Abort {
        session: u32,
    },
}

impl PrintRequest {
    /// Blobs: the PNG of every overlay or raster page in order, then for a
    /// document optionally its bytes, which replace the file at `source_path`.
    pub fn from_frame(frame: &Frame) -> Result<Self, PdfError> {
        let mut request: Self = frame.meta()?;
        match &mut request {
            Self::Document(job) => {
                let (pictures, document) = frame.blobs_and_optional(job.overlays.len())?;
                for (overlay, png) in job.overlays.iter_mut().zip(pictures) {
                    overlay.png = png.to_vec();
                }
                job.source_bytes = document.map(<[u8]>::to_vec);
            }
            Self::Sheet { pages, .. } => {
                for (index, page) in pages.iter_mut().enumerate() {
                    page.png = frame.blob(index)?.to_vec();
                }
            }
            Self::Begin { .. } | Self::End { .. } | Self::Abort { .. } => {}
        }
        Ok(request)
    }
}

#[derive(Debug, Default, Serialize)]
pub struct PrintResponse {
    /// Set when Windows could not open or render the PDF. The caller should use
    /// a `Begin` session instead.
    pub fallback_reason: Option<String>,
    /// True if the renderer failed halfway: the job was cancelled, but its first
    /// sheets may already be on paper, so ask before printing again.
    pub job_cancelled: bool,
    pub session: Option<u32>,
    /// Pages of every sheet to send, in order, with copies already expanded.
    pub sheets: Vec<Vec<u32>>,
}

#[derive(Debug, Clone, Serialize)]
struct PrintProgress {
    done: usize,
    total: usize,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Printer driver settings: a DEVMODEW followed by private driver data.
#[derive(Clone)]
struct DevMode(Vec<u64>); // u64 keeps the structure aligned

impl DevMode {
    fn with_size(bytes: usize) -> Self {
        Self(vec![
            0;
            bytes.max(std::mem::size_of::<DEVMODEW>()).div_ceil(8)
        ])
    }

    fn as_ptr(&self) -> *const DEVMODEW {
        self.0.as_ptr().cast()
    }

    fn as_mut_ptr(&mut self) -> *mut DEVMODEW {
        self.0.as_mut_ptr().cast()
    }
}

/// Last settings confirmed in the driver dialog, with the printer they belong to.
static PREFERENCES: Mutex<Option<(String, DevMode)>> = Mutex::new(None);

fn saved_preferences(printer: &str) -> Option<DevMode> {
    lock(&PREFERENCES)
        .as_ref()
        .filter(|(name, _)| name == printer)
        .map(|(_, devmode)| devmode.clone())
}

/// Lists all installed Windows printers and identifies the system default printer.
/// Uses 100% native Win32 API calls (EnumPrintersW / GetDefaultPrinterW) in-process:
/// 0ms execution time, ZERO child processes, and completely eliminates any cmd/powershell flash!
#[tauri::command]
pub async fn get_system_printers() -> Result<PrinterListResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut default_printer = String::new();
        unsafe {
            let mut needed = 0u32;
            GetDefaultPrinterW(null_mut(), &mut needed);
            if needed > 0 {
                let mut buf = vec![0u16; needed as usize];
                if GetDefaultPrinterW(buf.as_mut_ptr(), &mut needed) != 0 {
                    let len = needed.saturating_sub(1) as usize;
                    default_printer = String::from_utf16_lossy(&buf[..len]);
                }
            }
        }

        let mut printers = Vec::new();
        unsafe {
            let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
            let mut needed = 0u32;
            let mut returned = 0u32;

            EnumPrintersW(flags, null(), 4, null_mut(), 0, &mut needed, &mut returned);
            if needed > 0 {
                let mut buf = vec![0u8; needed as usize];
                if EnumPrintersW(
                    flags,
                    null(),
                    4,
                    buf.as_mut_ptr(),
                    needed,
                    &mut needed,
                    &mut returned,
                ) != 0
                {
                    let slice = std::slice::from_raw_parts(
                        buf.as_ptr() as *const PRINTER_INFO_4W,
                        returned as usize,
                    );
                    for item in slice {
                        if !item.pPrinterName.is_null() {
                            let mut len = 0;
                            while *item.pPrinterName.add(len) != 0 {
                                len += 1;
                            }
                            let name_slice = std::slice::from_raw_parts(item.pPrinterName, len);
                            let name = String::from_utf16_lossy(name_slice);
                            let is_default = !default_printer.is_empty() && name == default_printer;
                            printers.push(PrinterInfo { name, is_default });
                        }
                    }
                }
            }
        }

        // If no default was found, pick the first
        if default_printer.is_empty() && !printers.is_empty() {
            default_printer = printers[0].name.clone();
            printers[0].is_default = true;
        }

        // If for any reason winspool returned 0 printers, provide safe fallback
        if printers.is_empty() {
            printers.push(PrinterInfo {
                name: "Varsayılan Sistem Yazıcısı".to_string(),
                is_default: true,
            });
            default_printer = "Varsayılan Sistem Yazıcısı".to_string();
        }

        Ok(PrinterListResult {
            printers,
            default_printer,
        })
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Opens native Windows printer properties dialog (DocumentProperties) for the selected printer.
///
/// The choices are kept in memory and applied to the jobs of this session only;
/// the printer's stored defaults are never modified.
#[tauri::command]
pub async fn open_printer_properties(printer_name: String) -> Result<bool, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let wide_name = to_wide(&printer_name);
        let mut hprinter = PRINTER_HANDLE::default();

        unsafe {
            if OpenPrinterW(wide_name.as_ptr(), &mut hprinter, null()) == 0
                || hprinter.Value.is_null()
            {
                return Err(PdfError::Custom(format!(
                    "Yazıcı açılamadı: {}",
                    printer_name
                )));
            }

            let size = DocumentPropertiesW(
                null_mut(),
                hprinter,
                wide_name.as_ptr(),
                null_mut(),
                null(),
                0,
            );
            if size <= 0 {
                ClosePrinter(hprinter);
                return Ok(false);
            }

            // Reopen the dialog with what the user picked earlier in this session.
            let previous = saved_preferences(&printer_name);
            let mut chosen = DevMode::with_size(size as usize);

            // Prompt user with native manufacturer driver properties dialog
            let ret = DocumentPropertiesW(
                null_mut(),
                hprinter,
                wide_name.as_ptr(),
                chosen.as_mut_ptr(),
                previous.as_ref().map_or(null(), DevMode::as_ptr),
                DM_IN_PROMPT | DM_OUT_BUFFER | if previous.is_some() { DM_IN_BUFFER } else { 0 },
            );

            ClosePrinter(hprinter);
            let accepted = ret == IDOK;
            if accepted {
                *lock(&PREFERENCES) = Some((printer_name, chosen));
            }
            Ok(accepted)
        }
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

// --- Layout ---

/// White space kept around each page of an N-up sheet.
const NUP_GUTTER_MM: f64 = 3.0;
const BORDER_MM: f64 = 0.2;
const BORDER_RGB: [u8; 3] = [203, 213, 225];

/// Sheet metrics in device pixels. The device origin is the top-left corner of
/// the printable area, which sits at `offset` on the physical sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeviceGeometry {
    pub dpi: (f64, f64),
    pub paper: (i32, i32),
    pub offset: (i32, i32),
    pub printable: (i32, i32),
}

impl DeviceGeometry {
    fn of(hdc: HDC) -> Self {
        let caps = |index: u32| unsafe { GetDeviceCaps(hdc, index as i32) };
        let printable = (caps(HORZRES).max(1), caps(VERTRES).max(1));
        Self {
            dpi: (
                f64::from(caps(LOGPIXELSX).max(1)),
                f64::from(caps(LOGPIXELSY).max(1)),
            ),
            // Some virtual devices report no physical size.
            paper: (
                caps(PHYSICALWIDTH).max(printable.0),
                caps(PHYSICALHEIGHT).max(printable.1),
            ),
            offset: (caps(PHYSICALOFFSETX).max(0), caps(PHYSICALOFFSETY).max(0)),
            printable,
        }
    }
}

/// Device-pixel rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Splits the pages into sheets and repeats them for the requested copies.
pub fn plan_sheets(pages: &[u32], options: &PrintOptions) -> Vec<Vec<u32>> {
    let copies = options.copies.clamp(1, 100) as usize;
    let sheets: Vec<Vec<u32>> = pages
        .chunks(options.pages_per_sheet.max(1) as usize)
        .map(<[u32]>::to_vec)
        .collect();
    if options.collate {
        std::iter::repeat_n(sheets, copies).flatten().collect()
    } else {
        sheets
            .into_iter()
            .flat_map(|sheet| std::iter::repeat_n(sheet, copies))
            .collect()
    }
}

fn is_landscape(orientation: Orientation, first_page_pt: (f64, f64)) -> bool {
    match orientation {
        Orientation::Auto => first_page_pt.0 > first_page_pt.1,
        Orientation::Portrait => false,
        Orientation::Landscape => true,
    }
}

/// Places the pages of one sheet (sizes in points) on the device.
pub fn place_pages(
    geometry: &DeviceGeometry,
    options: &PrintOptions,
    pages_pt: &[(f64, f64)],
) -> Vec<PixelRect> {
    let (dpi_x, dpi_y) = geometry.dpi;
    let mm_x = |mm: f64| mm / 25.4 * dpi_x;
    let mm_y = |mm: f64| mm / 25.4 * dpi_y;

    // Margins are measured from the paper edge; the unprintable rim is a lower bound.
    let span = |paper: i32, offset: i32, printable: i32, lead: f64, trail: f64| {
        let limit = f64::from(paper) * 0.4;
        let start = (lead.clamp(0.0, limit) - f64::from(offset)).max(0.0);
        let end = (f64::from(paper) - trail.clamp(0.0, limit) - f64::from(offset))
            .min(f64::from(printable));
        (start, (end - start).max(1.0))
    };
    let margins = &options.margins;
    let (left, width) = span(
        geometry.paper.0,
        geometry.offset.0,
        geometry.printable.0,
        mm_x(margins.left),
        mm_x(margins.right),
    );
    let (top, height) = span(
        geometry.paper.1,
        geometry.offset.1,
        geometry.printable.1,
        mm_y(margins.top),
        mm_y(margins.bottom),
    );

    // Centres a page in a box. `scale` gets the factor that would just fit and picks the real one.
    let place = |(x, y, w, h): (f64, f64, f64, f64),
                 (pt_w, pt_h): (f64, f64),
                 scale: &dyn Fn(f64) -> f64| {
        let full_w = pt_w.max(1.0) / 72.0 * dpi_x;
        let full_h = pt_h.max(1.0) / 72.0 * dpi_y;
        let factor = scale((w / full_w).min(h / full_h)).max(0.001);
        let (page_w, page_h) = (full_w * factor, full_h * factor);
        PixelRect {
            x: (x + (w - page_w) / 2.0).round() as i32,
            y: (y + (h - page_h) / 2.0).round() as i32,
            width: (page_w.round() as i32).max(1),
            height: (page_h.round() as i32).max(1),
        }
    };

    if options.pages_per_sheet <= 1 {
        let scale = |fit: f64| match options.sizing {
            SizingMode::Fit => fit,
            SizingMode::Actual => 1.0,
            SizingMode::Shrink => fit.min(1.0),
            SizingMode::Custom => options.custom_scale.clamp(1.0, 1000.0) / 100.0,
        };
        return pages_pt
            .iter()
            .map(|&page| place((left, top, width, height), page, &scale))
            .collect();
    }

    let landscape = geometry.paper.0 > geometry.paper.1;
    let (columns, rows) = match options.pages_per_sheet {
        2 if landscape => (2, 1),
        2 => (1, 2),
        3 | 4 => (2, 2),
        _ => (2, 3),
    };
    let (cell_w, cell_h) = (width / f64::from(columns), height / f64::from(rows));
    let (gap_x, gap_y) = (mm_x(NUP_GUTTER_MM), mm_y(NUP_GUTTER_MM));
    pages_pt
        .iter()
        .zip(0..columns * rows)
        .map(|(&page, i)| {
            let (column, row) = match options.page_order {
                PageOrder::Horizontal => (i % columns, i / columns),
                PageOrder::Vertical => (i / rows, i % rows),
            };
            let cell = (
                left + f64::from(column) * cell_w + gap_x,
                top + f64::from(row) * cell_h + gap_y,
                (cell_w - 2.0 * gap_x).max(1.0),
                (cell_h - 2.0 * gap_y).max(1.0),
            );
            place(cell, page, &|fit| fit)
        })
        .collect()
}

// --- Page content ---

/// Printers above this resolution get an integer fraction of it: 1200 DPI
/// devices are fed 600 DPI pixels, 720 DPI devices their native grid.
const TARGET_DPI: f64 = 600.0;
/// Upper bound for one uncompressed band.
const BAND_BYTES: usize = 48 * 1024 * 1024;
/// Stays below the Direct3D surface limit of the Windows renderer.
const MAX_TILE_SIDE: i32 = 8192;

/// A PDF opened with the renderer built into Windows.
pub struct NativePdf(PdfDocument);

impl NativePdf {
    pub fn open(bytes: &[u8]) -> windows::core::Result<Self> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
        for chunk in bytes.chunks(4 * 1024 * 1024) {
            writer.WriteBytes(chunk)?;
            writer.StoreAsync()?.get()?;
        }
        writer.DetachStream()?;
        PdfDocument::LoadFromStreamAsync(&stream)?.get().map(Self)
    }

    pub fn page_count(&self) -> windows::core::Result<u32> {
        self.0.PageCount()
    }

    /// Visible page size in points, with /Rotate and the crop box applied.
    pub fn page_size_pt(&self, page: u32) -> windows::core::Result<(f64, f64)> {
        let size = self.0.GetPage(page.saturating_sub(1))?.Size()?;
        // WinRT reports device independent pixels (1/96 inch).
        Ok((f64::from(size.Width) * 0.75, f64::from(size.Height) * 0.75))
    }
}

/// Renders `source` (in DIPs) of a page to `width` x `height` pixels on white.
fn render_region(
    page: &PdfPage,
    source: DipRect,
    width: i32,
    height: i32,
) -> Result<Band, SheetError> {
    let options = PdfPageRenderOptions::new()?;
    options.SetSourceRect(source)?;
    options.SetDestinationWidth(width as u32)?;
    options.SetDestinationHeight(height as u32)?;
    options.SetIsIgnoringHighContrast(true)?;
    // Uncompressed, so no time is lost in a PNG round trip.
    options.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId()?)?;

    let stream = InMemoryRandomAccessStream::new()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .get()?;
    let size = u32::try_from(stream.Size()?).unwrap_or(0);
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.get()?;
    let mut data = vec![0; size as usize];
    reader.ReadBytes(&mut data)?;
    Band::from_bmp(data)
        .filter(|band| (band.width, band.height) == (width as usize, height as usize))
        .ok_or_else(|| SheetError::Renderer("beklenmeyen görüntü biçimi".into()))
}

/// Why a sheet could not be drawn. Only renderer failures justify a pdf.js retry.
#[derive(Debug)]
pub enum SheetError {
    Renderer(String),
    Other(PdfError),
}

impl From<windows::core::Error> for SheetError {
    fn from(error: windows::core::Error) -> Self {
        Self::Renderer(error.to_string())
    }
}

impl From<PdfError> for SheetError {
    fn from(error: PdfError) -> Self {
        Self::Other(error)
    }
}

impl From<SheetError> for PdfError {
    fn from(error: SheetError) -> Self {
        match error {
            SheetError::Renderer(reason) => {
                PdfError::Custom(format!("Windows PDF işleyicisi hatası: {reason}"))
            }
            SheetError::Other(error) => error,
        }
    }
}

/// Uncompressed BGR(X) pixels as they sit in a BMP file.
struct Band {
    data: Vec<u8>,
    offset: usize,
    stride: usize,
    /// Bytes per pixel, 3 or 4.
    step: usize,
    bottom_up: bool,
    width: usize,
    height: usize,
}

impl Band {
    fn white(width: usize, height: usize) -> Self {
        Self {
            data: vec![255; width * height * 4],
            offset: 0,
            stride: width * 4,
            step: 4,
            bottom_up: false,
            width,
            height,
        }
    }

    fn from_bmp(data: Vec<u8>) -> Option<Self> {
        let u32_at = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if !data.starts_with(b"BM") {
            return None;
        }
        let offset = u32_at(10)? as usize;
        let width = u32_at(18)? as usize;
        let signed_height = u32_at(22)? as i32;
        let step = match u16::from_le_bytes(data.get(28..30)?.try_into().ok()?) {
            24 => 3,
            32 => 4,
            _ => return None,
        };
        let height = signed_height.unsigned_abs() as usize;
        let stride = (width * step).next_multiple_of(4);
        (data.len() >= offset + stride * height).then_some(Self {
            data,
            offset,
            stride,
            step,
            bottom_up: signed_height > 0,
            width,
            height,
        })
    }

    fn row_range(&self, y: usize) -> std::ops::Range<usize> {
        let line = if self.bottom_up {
            self.height - 1 - y
        } else {
            y
        };
        let start = self.offset + line * self.stride;
        start..start + self.width * self.step
    }

    fn row(&self, y: usize) -> &[u8] {
        &self.data[self.row_range(y)]
    }

    fn row_mut(&mut self, y: usize) -> &mut [u8] {
        let range = self.row_range(y);
        &mut self.data[range]
    }

    fn to_grayscale(&mut self) {
        let step = self.step;
        for y in 0..self.height {
            for px in self.row_mut(y).chunks_exact_mut(step) {
                let luma =
                    (u32::from(px[0]) * 29 + u32::from(px[1]) * 150 + u32::from(px[2]) * 77) >> 8;
                px[..3].fill(luma as u8);
            }
        }
    }
}

/// A page-sized picture with premultiplied alpha.
pub struct Layer {
    image: RgbaImage,
}

impl Layer {
    pub fn from_png(png: &[u8]) -> Result<Self, PdfError> {
        let mut image = image::load_from_memory(png)
            .map_err(|e| PdfError::Custom(format!("Baskı sayfası ayrıştırılamadı: {e}")))?
            .into_rgba8();
        for px in image.pixels_mut() {
            let alpha = u32::from(px[3]);
            if alpha < 255 {
                for channel in &mut px.0[..3] {
                    *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
        }
        Ok(Self { image })
    }

    /// Reduces pictures much finer than the `width` x `height` pixels they are
    /// drawn at; the bilinear sampling in `blend` would otherwise skip detail.
    fn fit_to(&mut self, width: i32, height: i32) {
        let (width, height) = (width.max(1) as u32, height.max(1) as u32);
        if self.image.width() * 2 > width * 3 && self.image.height() * 2 > height * 3 {
            self.image = image::imageops::resize(
                &self.image,
                width,
                height,
                image::imageops::FilterType::Triangle,
            );
        }
    }

    /// Blends the part of the picture covered by `band` over it. `origin` and
    /// `scale` map band pixels to page fractions.
    fn blend(&self, band: &mut Band, origin: (f64, f64), scale: (f64, f64)) {
        let (w, h) = (self.image.width() as usize, self.image.height() as usize);
        let pixels = self.image.as_raw();
        // Neighbouring texels and the weight of the second one for every band column / row.
        let axis = |i: usize, origin: f64, scale: f64, size: usize| {
            let at = ((origin + (i as f64 + 0.5) * scale) * size as f64 - 0.5)
                .clamp(0.0, (size - 1) as f64);
            let first = at as usize;
            (
                first,
                (first + 1).min(size - 1),
                ((at - first as f64) * 256.0) as u32,
            )
        };
        let columns: Vec<_> = (0..band.width)
            .map(|x| axis(x, origin.0, scale.0, w))
            .collect();
        let step = band.step;
        for y in 0..band.height {
            let (y0, y1, fy) = axis(y, origin.1, scale.1, h);
            let (upper, lower) = (
                &pixels[y0 * w * 4..][..w * 4],
                &pixels[y1 * w * 4..][..w * 4],
            );
            // Overlays are mostly empty; skip rows without any ink.
            if upper.iter().chain(lower).all(|&v| v == 0) {
                continue;
            }
            for (px, &(x0, x1, fx)) in band.row_mut(y).chunks_exact_mut(step).zip(&columns) {
                let sample = |c: usize| {
                    let mix = |row: &[u8]| {
                        u32::from(row[x0 * 4 + c]) * (256 - fx) + u32::from(row[x1 * 4 + c]) * fx
                    };
                    (mix(upper) * (256 - fy) + mix(lower) * fy + (1 << 15)) >> 16
                };
                let alpha = sample(3);
                if alpha == 0 {
                    continue;
                }
                for (dst, src) in [(0, 2), (1, 1), (2, 0)] {
                    let below = (u32::from(px[dst]) * (255 - alpha) + 127) / 255;
                    px[dst] = (sample(src) + below).min(255) as u8;
                }
            }
        }
    }
}

pub enum PageContent {
    Blank,
    /// 1-based page number of the document passed to `draw_sheet`.
    Native(u32),
    Raster(Layer),
}

pub struct SheetPage {
    pub size_pt: (f64, f64),
    pub content: PageContent,
    pub overlay: Option<Layer>,
}

// --- Drawing ---

/// Draws one sheet to a device context. Works on any DC, so tests can use a
/// memory bitmap instead of a printer.
///
/// # Safety
/// `hdc` must be a valid device context owned by the calling thread.
pub unsafe fn draw_sheet(
    hdc: HDC,
    geometry: &DeviceGeometry,
    options: &PrintOptions,
    pdf: Option<&NativePdf>,
    pages: &mut [SheetPage],
) -> Result<(), SheetError> {
    let sizes: Vec<_> = pages.iter().map(|page| page.size_pt).collect();
    // Enlarged pixels must be exact copies, not merged ones.
    SetStretchBltMode(hdc, COLORONCOLOR);
    for (page, dest) in pages.iter_mut().zip(place_pages(geometry, options, &sizes)) {
        draw_page(hdc, geometry, options, pdf, page, dest)?;
        if options.pages_per_sheet > 1 && options.page_borders {
            draw_border(hdc, geometry, dest);
        }
    }
    Ok(())
}

unsafe fn draw_page(
    hdc: HDC,
    geometry: &DeviceGeometry,
    options: &PrintOptions,
    pdf: Option<&NativePdf>,
    page: &mut SheetPage,
    dest: PixelRect,
) -> Result<(), SheetError> {
    // Device pixels per rendered pixel.
    let zoom = |dpi: f64| ((dpi / TARGET_DPI).round() as i32).max(1);
    let (zoom_x, zoom_y) = (zoom(geometry.dpi.0), zoom(geometry.dpi.1));

    // Only the part inside the printable area is rendered.
    let (left, top) = (dest.x.max(0), dest.y.max(0));
    let right = (dest.x + dest.width).min(geometry.printable.0);
    let bottom = (dest.y + dest.height).min(geometry.printable.1);
    if left >= right || top >= bottom {
        return Ok(());
    }

    let native = match (&page.content, pdf) {
        (PageContent::Native(number), Some(pdf)) => {
            let native = pdf.0.GetPage(number.saturating_sub(1))?;
            let size = native.Size()?;
            Some((native, f64::from(size.Width), f64::from(size.Height)))
        }
        (PageContent::Native(_), None) => return Err(PdfError::EmptyOutput.into()),
        _ => None,
    };
    let mut layers = Vec::new();
    if let PageContent::Raster(layer) = &mut page.content {
        layers.push(layer);
    }
    layers.extend(page.overlay.as_mut());
    for layer in &mut layers {
        layer.fit_to(dest.width / zoom_x, dest.height / zoom_y);
    }

    let (page_w, page_h) = (f64::from(dest.width), f64::from(dest.height));
    let tile_w = MAX_TILE_SIDE;
    let mut x = left;
    while x < right {
        let columns = (right - x).div_euclid(zoom_x).max(1).min(tile_w);
        let band_rows = (BAND_BYTES / (columns as usize * 4)).min(MAX_TILE_SIDE as usize) as i32;
        let mut y = top;
        while y < bottom {
            let rows = (bottom - y).div_euclid(zoom_y).max(1).min(band_rows);
            // This tile as fractions of the page.
            let origin = (
                f64::from(x - dest.x) / page_w,
                f64::from(y - dest.y) / page_h,
            );
            let scale = (f64::from(zoom_x) / page_w, f64::from(zoom_y) / page_h);

            let mut band = match &native {
                Some((native, dip_w, dip_h)) => {
                    let source = DipRect {
                        X: (origin.0 * dip_w) as f32,
                        Y: (origin.1 * dip_h) as f32,
                        Width: (f64::from(columns) * scale.0 * dip_w) as f32,
                        Height: (f64::from(rows) * scale.1 * dip_h) as f32,
                    };
                    render_region(native, source, columns, rows)?
                }
                None => Band::white(columns as usize, rows as usize),
            };
            for layer in &layers {
                layer.blend(&mut band, origin, scale);
            }
            if options.grayscale {
                band.to_grayscale();
            }
            emit_band(hdc, &band, (x, y), (zoom_x, zoom_y))?;
            y += rows * zoom_y;
        }
        x += columns * zoom_x;
    }
    if let Some((native, ..)) = native {
        // Frees the decoded page content; the document would keep it otherwise.
        native.Close()?;
    }
    Ok(())
}

/// Sends a band to the device, leaving out white areas and storing colourless
/// parts with one byte per pixel. This keeps spool files of text pages small.
unsafe fn emit_band(
    hdc: HDC,
    band: &Band,
    origin: (i32, i32),
    zoom: (i32, i32),
) -> Result<(), PdfError> {
    const STRIP_ROWS: usize = 128;
    let step = band.step;
    let mut bits = Vec::new();
    let mut top = 0;
    while top < band.height {
        let bottom = (top + STRIP_ROWS).min(band.height);
        let is_white = |px: &[u8]| px[0] == 255 && px[1] == 255 && px[2] == 255;

        let (mut first_col, mut last_col) = (band.width, 0);
        let (mut first_row, mut last_row) = (bottom, top);
        for y in top..bottom {
            let row = band.row(y);
            if let Some(first) = row.chunks_exact(step).position(|px| !is_white(px)) {
                let last = row
                    .chunks_exact(step)
                    .rposition(|px| !is_white(px))
                    .unwrap_or(first);
                first_col = first_col.min(first);
                last_col = last_col.max(last);
                first_row = first_row.min(y);
                last_row = y;
            }
        }
        top = bottom;
        if first_col == band.width {
            continue;
        }

        let (width, height) = (last_col - first_col + 1, last_row - first_row + 1);
        let used = |y: usize| &band.row(y)[first_col * step..(last_col + 1) * step];
        let gray = (first_row..=last_row).all(|y| {
            used(y)
                .chunks_exact(step)
                .all(|px| px[0] == px[1] && px[1] == px[2])
        });

        let bytes_per_pixel = if gray { 1 } else { 3 };
        let stride = (width * bytes_per_pixel).next_multiple_of(4);
        bits.clear();
        bits.resize(stride * height, 0u8);
        for (line, y) in bits.chunks_exact_mut(stride).zip(first_row..) {
            for (out, px) in line
                .chunks_exact_mut(bytes_per_pixel)
                .zip(used(y).chunks_exact(step))
            {
                out.copy_from_slice(&px[..bytes_per_pixel]);
            }
        }

        let copied = StretchDIBits(
            hdc,
            origin.0 + first_col as i32 * zoom.0,
            origin.1 + first_row as i32 * zoom.1,
            width as i32 * zoom.0,
            height as i32 * zoom.1,
            0,
            0,
            width as i32,
            height as i32,
            bits.as_ptr().cast(),
            (&DibHeader::new(width, height, gray) as *const DibHeader).cast(),
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        if copied == 0 || copied == GDI_ERROR {
            return Err(PdfError::Custom(
                "Yazıcı sürücüsü sayfa görüntüsünü kabul etmedi.".into(),
            ));
        }
    }
    Ok(())
}

/// BITMAPINFO with room for a full 8-bit palette.
#[repr(C)]
struct DibHeader {
    header: BITMAPINFOHEADER,
    palette: [RGBQUAD; 256],
}

impl DibHeader {
    fn new(width: usize, height: usize, gray: bool) -> Self {
        Self {
            header: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // Top-down
                biPlanes: 1,
                biBitCount: if gray { 8 } else { 24 },
                biCompression: BI_RGB,
                ..Default::default()
            },
            palette: std::array::from_fn(|i| {
                let level = i as u8;
                RGBQUAD {
                    rgbBlue: level,
                    rgbGreen: level,
                    rgbRed: level,
                    rgbReserved: 0,
                }
            }),
        }
    }
}

unsafe fn draw_border(hdc: HDC, geometry: &DeviceGeometry, page: PixelRect) {
    let line_x = ((BORDER_MM / 25.4 * geometry.dpi.0).round() as i32).max(1);
    let line_y = ((BORDER_MM / 25.4 * geometry.dpi.1).round() as i32).max(1);
    let (right, bottom) = (page.x + page.width, page.y + page.height);
    let [r, g, b] = BORDER_RGB.map(u32::from);
    let brush = CreateSolidBrush(r | g << 8 | b << 16);
    for side in [
        RECT {
            left: page.x,
            top: page.y,
            right,
            bottom: page.y + line_y,
        },
        RECT {
            left: page.x,
            top: bottom - line_y,
            right,
            bottom,
        },
        RECT {
            left: page.x,
            top: page.y,
            right: page.x + line_x,
            bottom,
        },
        RECT {
            left: right - line_x,
            top: page.y,
            right,
            bottom,
        },
    ] {
        FillRect(hdc, &side, brush);
    }
    DeleteObject(brush);
}

// --- Print job ---

/// An open spooler job. Dropping it without `finish` cancels the job.
/// GDI ties the context to the creating thread, so a job never changes threads.
struct PrinterJob {
    hdc: HDC,
    printer: String,
    landscape: bool,
    started: bool,
}

impl PrinterJob {
    fn start(options: &PrintOptions, landscape: bool) -> Result<Self, PdfError> {
        let printer = to_wide(&options.printer_name);
        let driver = to_wide("WINSPOOL");
        let devmode = job_devmode(&options.printer_name, landscape);
        let hdc = unsafe {
            CreateDCW(
                driver.as_ptr(),
                printer.as_ptr(),
                null(),
                devmode.as_ref().map_or(null(), DevMode::as_ptr),
            )
        };
        if hdc.is_null() {
            return Err(PdfError::Custom(format!(
                "Yazıcı aygıt içeriği (DC) oluşturulamadı: {}",
                options.printer_name
            )));
        }
        let mut job = Self {
            hdc,
            printer: options.printer_name.clone(),
            landscape,
            started: false,
        };

        let title = to_wide(&options.doc_title);
        let output = options
            .output_file
            .as_ref()
            .map(|path| to_wide(&path.to_string_lossy()));
        let info = DOCINFOW {
            cbSize: std::mem::size_of::<DOCINFOW>() as i32,
            lpszDocName: title.as_ptr(),
            lpszOutput: output.as_ref().map_or(null(), |path| path.as_ptr()),
            lpszDatatype: null(),
            fwType: 0,
        };
        if unsafe { StartDocW(hdc, &info) } <= 0 {
            return Err(PdfError::Custom(
                "Yazdırma işi (StartDoc) başlatılamadı.".into(),
            ));
        }
        job.started = true;
        Ok(job)
    }

    fn print_sheet(
        &mut self,
        options: &PrintOptions,
        pdf: Option<&NativePdf>,
        pages: &mut [SheetPage],
    ) -> Result<(), SheetError> {
        let Some(first) = pages.first() else {
            return Ok(());
        };
        let landscape = is_landscape(options.orientation, first.size_pt);
        unsafe {
            if landscape != self.landscape {
                if let Some(devmode) = job_devmode(&self.printer, landscape) {
                    ResetDCW(self.hdc, devmode.as_ptr());
                }
                self.landscape = landscape;
            }
            if StartPage(self.hdc) <= 0 {
                return Err(PdfError::Custom("Yazıcı yeni sayfayı başlatamadı.".into()).into());
            }
            draw_sheet(self.hdc, &DeviceGeometry::of(self.hdc), options, pdf, pages)?;
            if EndPage(self.hdc) <= 0 {
                return Err(
                    PdfError::Custom("Sayfa yazdırma kuyruğuna iletilemedi.".into()).into(),
                );
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(), PdfError> {
        self.started = false;
        if unsafe { EndDoc(self.hdc) } <= 0 {
            return Err(PdfError::Custom("Yazdırma işi tamamlanamadı.".into()));
        }
        Ok(())
    }
}

impl Drop for PrinterJob {
    fn drop(&mut self) {
        unsafe {
            if self.started {
                AbortDoc(self.hdc);
            }
            DeleteDC(self.hdc);
        }
    }
}

/// Driver settings for one job: the user's choices from the properties dialog
/// (or the printer defaults) with our orientation. `None` lets GDI use defaults.
fn job_devmode(printer: &str, landscape: bool) -> Option<DevMode> {
    let name = to_wide(printer);
    let mut handle = PRINTER_HANDLE::default();
    unsafe {
        if OpenPrinterW(name.as_ptr(), &mut handle, null()) == 0 {
            return None;
        }
        let call = |output: *mut DEVMODEW, input: *const DEVMODEW, mode: u32| {
            DocumentPropertiesW(null_mut(), handle, name.as_ptr(), output, input, mode)
        };
        let size = call(null_mut(), null(), 0);
        let devmode = (size > 0)
            .then(|| DevMode::with_size(size as usize))
            .and_then(|mut result| {
                let mut wanted = match saved_preferences(printer) {
                    Some(saved) => saved,
                    None => {
                        let mut defaults = result.clone();
                        if call(defaults.as_mut_ptr(), null(), DM_OUT_BUFFER) != IDOK {
                            return None;
                        }
                        defaults
                    }
                };
                let fields = &mut *wanted.as_mut_ptr();
                fields.dmFields |= DM_ORIENTATION | DM_COPIES;
                fields.Anonymous1.Anonymous1.dmOrientation = if landscape {
                    DMORIENT_LANDSCAPE
                } else {
                    DMORIENT_PORTRAIT
                } as i16;
                // Copies are laid out by `plan_sheets`; the driver must not multiply them.
                fields.Anonymous1.Anonymous1.dmCopies = 1;
                (call(
                    result.as_mut_ptr(),
                    wanted.as_ptr(),
                    DM_IN_BUFFER | DM_OUT_BUFFER,
                ) == IDOK)
                    .then_some(result)
            });
        ClosePrinter(handle);
        devmode
    }
}

/// Returns the bytes to print for a file on disk. Files saved by PDFKit carry
/// their annotations as baked overlays plus editor data; the frontend sends
/// those annotations itself, so the baked copy has to go.
pub fn load_source(path: &str) -> Result<Vec<u8>, PdfError> {
    let bytes = std::fs::read(path)?;
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|window| window == needle);
    // The marker is only invisible when the catalog sits in an object stream.
    if contains(b"PDFKit_OverlayStreams") || contains(b"/ObjStm") {
        let editor = super::annotate::read_editor_document(std::path::Path::new(path));
        if let Ok(Some(clean)) = editor.map(|result| result.clean_pdf_bytes) {
            return Ok(clean);
        }
    }
    Ok(bytes)
}

/// Prints a PDF with the Windows renderer. Printer problems are errors; files
/// the renderer cannot handle are reported through `fallback_reason`.
pub fn print_document(
    mut job: DocumentJob,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<PrintResponse, PdfError> {
    if job.pages.is_empty() {
        return Err(PdfError::EmptyOutput);
    }
    let bytes = match job.source_bytes.take() {
        Some(bytes) => bytes,
        None => load_source(&job.source_path)?,
    };

    let fallback = |reason: String, job_cancelled: bool| PrintResponse {
        fallback_reason: Some(reason),
        job_cancelled,
        ..Default::default()
    };

    // Unsupported files should be noticed before the job starts.
    let probe = || -> Result<(NativePdf, u32), SheetError> {
        let pdf = NativePdf::open(&bytes)?;
        let count = pdf.page_count()?;
        let first = pdf.0.GetPage(job.pages[0].saturating_sub(1))?;
        let size = first.Size()?;
        render_region(
            &first,
            DipRect {
                X: 0.0,
                Y: 0.0,
                Width: size.Width,
                Height: size.Height,
            },
            32,
            32,
        )?;
        Ok((pdf, count))
    };
    let (pdf, page_count) = match probe() {
        Ok(opened) => opened,
        Err(error) => return Ok(fallback(PdfError::from(error).to_string(), false)),
    };
    drop(bytes);
    if let Some(&page) = job
        .pages
        .iter()
        .find(|&&page| page == 0 || page > page_count)
    {
        return Ok(fallback(
            PdfError::PageOutOfBounds { page, page_count }.to_string(),
            false,
        ));
    }

    let options = &job.options;
    let sheets = plan_sheets(&job.pages, options);
    let size_of = |page: u32| pdf.page_size_pt(page).map_err(SheetError::from);
    let first_size = size_of(job.pages[0])?;
    let mut printer = PrinterJob::start(options, is_landscape(options.orientation, first_size))?;
    for (index, sheet) in sheets.iter().enumerate() {
        let mut pages = Vec::with_capacity(sheet.len());
        for &number in sheet {
            let overlay = job.overlays.iter().find(|overlay| overlay.page == number);
            pages.push(SheetPage {
                size_pt: size_of(number)?,
                content: if job.marks_only {
                    PageContent::Blank
                } else {
                    PageContent::Native(number)
                },
                overlay: overlay
                    .map(|overlay| Layer::from_png(&overlay.png))
                    .transpose()?,
            });
        }
        match printer.print_sheet(options, Some(&pdf), &mut pages) {
            Ok(()) => {}
            // Returning drops `printer`, which cancels the job.
            Err(SheetError::Renderer(reason)) => {
                return Ok(fallback(
                    format!("Sayfa {} işlenemedi: {reason}", sheet[0]),
                    true,
                ));
            }
            Err(SheetError::Other(error)) => return Err(error),
        }
        on_progress(index + 1, sheets.len());
    }
    printer.finish()?;
    Ok(PrintResponse::default())
}

// --- Fallback session ---

type Reply = mpsc::Sender<Result<(), PdfError>>;

enum SessionMessage {
    Sheet(Vec<RasterPage>, Reply),
    End(Reply),
}

struct Session {
    id: u32,
    messages: mpsc::Sender<SessionMessage>,
}

/// The running pdf.js job. Replacing or clearing it drops the channel, which
/// makes its thread cancel the unfinished job.
static SESSION: Mutex<Option<Session>> = Mutex::new(None);
static NEXT_SESSION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// Starts a job fed by `send_sheet`. The printer is only opened with the first
/// sheet, whose page size decides the orientation.
pub fn begin_session(options: PrintOptions) -> u32 {
    let (messages, inbox) = mpsc::channel();
    let id = NEXT_SESSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        let mut job: Option<PrinterJob> = None;
        while let Ok(message) = inbox.recv() {
            match message {
                SessionMessage::Sheet(pages, reply) => {
                    let result = print_raster_sheet(&mut job, &options, pages);
                    let failed = result.is_err();
                    let _ = reply.send(result);
                    if failed {
                        return;
                    }
                }
                SessionMessage::End(reply) => {
                    let _ = reply.send(
                        job.take()
                            .map_or(Err(PdfError::EmptyOutput), PrinterJob::finish),
                    );
                    return;
                }
            }
        }
    });
    *lock(&SESSION) = Some(Session { id, messages });
    id
}

fn print_raster_sheet(
    job: &mut Option<PrinterJob>,
    options: &PrintOptions,
    pages: Vec<RasterPage>,
) -> Result<(), PdfError> {
    let mut sheet = Vec::with_capacity(pages.len());
    for page in pages {
        sheet.push(SheetPage {
            size_pt: (page.width_pt, page.height_pt),
            content: PageContent::Raster(Layer::from_png(&page.png)?),
            overlay: None,
        });
    }
    let first = sheet.first().ok_or(PdfError::EmptyOutput)?;
    let job = match job {
        Some(job) => job,
        None => job.insert(PrinterJob::start(
            options,
            is_landscape(options.orientation, first.size_pt),
        )?),
    };
    Ok(job.print_sheet(options, None, &mut sheet)?)
}

fn ask_session(id: u32, message: impl FnOnce(Reply) -> SessionMessage) -> Result<(), PdfError> {
    let gone = || PdfError::Custom("Yazdırma oturumu artık açık değil.".into());
    let (reply, answer) = mpsc::channel();
    {
        let session = lock(&SESSION);
        let session = session
            .as_ref()
            .filter(|session| session.id == id)
            .ok_or_else(gone)?;
        session.messages.send(message(reply)).map_err(|_| gone())?;
    }
    answer.recv().map_err(|_| gone())?
}

/// Prints the next sheet and waits until it is spooled.
pub fn send_sheet(id: u32, pages: Vec<RasterPage>) -> Result<(), PdfError> {
    ask_session(id, |reply| SessionMessage::Sheet(pages, reply))
}

pub fn end_session(id: u32) -> Result<(), PdfError> {
    let result = ask_session(id, SessionMessage::End);
    abort_session(id);
    result
}

/// Cancels the job unless it has already ended.
pub fn abort_session(id: u32) {
    let mut session = lock(&SESSION);
    if session.as_ref().is_some_and(|session| session.id == id) {
        *session = None;
    }
}

/// Prints straight to the Windows spooler without any browser dialog.
/// Emits `print-progress` after every sheet of a `Document` job.
#[tauri::command]
pub async fn direct_print_pages(
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<PrintResponse, PdfError> {
    let frame = Frame::from_request(&request)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut response = PrintResponse::default();
        let payload = PrintRequest::from_frame(&frame)?;
        drop(frame);
        match payload {
            PrintRequest::Document(job) => {
                response = print_document(job, |done, total| {
                    let _ = app.emit("print-progress", PrintProgress { done, total });
                })?;
            }
            PrintRequest::Begin { options, pages } => {
                response.sheets = plan_sheets(&pages, &options);
                response.session = Some(begin_session(options));
            }
            PrintRequest::Sheet { session, pages } => send_sheet(session, pages)?,
            PrintRequest::End { session } => end_session(session)?,
            PrintRequest::Abort { session } => abort_session(session),
        }
        Ok(response)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}
