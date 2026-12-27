use crate::error::PdfError;
use crate::load::load_pdf;
use crate::pagetree::{extract_pages, Pick};
use crate::types::OpResult;
use std::path::Path;

/// Rotates pages of a PDF by a relative angle.
///
/// - `angle` must be a multiple of 90 (positive = clockwise).
/// - An empty `pages` list rotates every page.
/// - Rotation is cumulative: the delta is added to each page's existing (or
///   inherited) `/Rotate` value and normalized to `0..360`.
#[tauri::command]
pub async fn rotate_pages(
    input: String,
    pages: Vec<u32>,
    angle: i64,
    output: String,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        rotate_document(Path::new(&input), &pages, angle, Path::new(&output))
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn rotate_document(
    input: &Path,
    pages: &[u32],
    angle: i64,
    output: &Path,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    if angle % 90 != 0 {
        return Err(PdfError::InvalidAngle(angle));
    }

    let doc = load_pdf(input)?;

    let page_map = doc.get_pages();
    let page_count = page_map.len() as u32;
    if page_count == 0 {
        return Err(PdfError::EmptyOutput);
    }

    if let Some(&page) = pages.iter().find(|page| !page_map.contains_key(page)) {
        return Err(PdfError::PageOutOfBounds { page, page_count });
    }
    let picks: Vec<Pick> = page_map
        .iter()
        .map(|(number, id)| (*id, if pages.is_empty() || pages.contains(number) { angle } else { 0 }))
        .collect();
    extract_pages(&doc, &picks)?.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    Ok(result)
}
