use crate::error::PdfError;
use crate::load::load_pdf;
use crate::pagetree::{extract_pages, resolve_named_destinations, Pick};
use crate::types::OpResult;
use serde::Deserialize;
use std::path::Path;

/// One entry of the desired output page order.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct OrganizePage {
    /// 1-based page number in the source document.
    pub source_page: u32,
    /// Extra rotation to apply on top of the page's current /Rotate.
    pub rotate_delta: i64,
}

/// Rebuilds a PDF with pages reordered, duplicated, removed and/or rotated
/// in a single pass — the backend for the drag & drop "Organize" screen.
///
/// `pages` is the exact desired output order; omitting a source page deletes
/// it, repeating it duplicates it.
///
/// Deleted pages leave nothing behind in the output, see [`extract_pages`].
#[tauri::command]
pub async fn organize_pdf(
    input: String,
    pages: Vec<OrganizePage>,
    output: String,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        organize_document(Path::new(&input), &pages, Path::new(&output))
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn organize_document(
    input: &Path,
    pages: &[OrganizePage],
    output: &Path,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    if pages.is_empty() {
        return Err(PdfError::EmptyOutput);
    }

    let mut doc = load_pdf(input)?;

    let page_map = doc.get_pages();
    let page_count = page_map.len() as u32;

    // Resolve target page IDs up front (validates bounds before mutating).
    let mut picks: Vec<Pick> = Vec::with_capacity(pages.len());
    for op in pages {
        if op.rotate_delta % 90 != 0 {
            return Err(PdfError::InvalidAngle(op.rotate_delta));
        }
        let id = *page_map
            .get(&op.source_page)
            .ok_or(PdfError::PageOutOfBounds {
                page: op.source_page,
                page_count,
            })?;
        picks.push((id, op.rotate_delta));
    }

    resolve_named_destinations(&mut doc);
    let mut organized = extract_pages(&doc, &picks)?;
    drop(doc);
    organized.compress();
    organized.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: pages.len() as u32,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    Ok(result)
}
