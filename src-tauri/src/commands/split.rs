use crate::error::PdfError;
use crate::load::load_pdf;
use crate::pagetree::{extract_pages, resolve_named_destinations, Pick};
use crate::types::OpResult;
use serde::Deserialize;
use std::path::Path;

/// Inclusive 1-based page range, e.g. `{ start: 1, end: 5 }`.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct PageRange {
    pub start: u32,
    pub end: u32,
}

/// Splits a PDF into multiple files, one per page range.
///
/// - Ranges are 1-based and inclusive.
/// - An empty `ranges` list means "extract every page into its own file".
/// - Output file names: `<stem>_p<start>-<end>.pdf` inside `output_dir`.
///
/// Each file only contains what its own pages need, see [`extract_pages`].
#[tauri::command]
pub async fn split_pdf(
    input: String,
    ranges: Vec<PageRange>,
    output_dir: String,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        split_document(
            Path::new(&input),
            &ranges,
            Path::new(&output_dir),
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn split_document(
    input: &Path,
    ranges: &[PageRange],
    output_dir: &Path,
) -> Result<OpResult, PdfError> {
    let mut doc = load_pdf(input)?;

    let page_map = doc.get_pages();
    let page_count = page_map.len() as u32;
    if page_count == 0 {
        return Err(PdfError::EmptyOutput);
    }

    // Default mode: every page becomes its own file.
    let effective: Vec<PageRange> = if ranges.is_empty() {
        (1..=page_count)
            .map(|p| PageRange { start: p, end: p })
            .collect()
    } else {
        ranges.to_vec()
    };

    for r in &effective {
        if r.start == 0 || r.end < r.start || r.end > page_count {
            return Err(PdfError::InvalidRange {
                start: r.start,
                end: r.end,
                page_count,
            });
        }
    }

    std::fs::create_dir_all(output_dir)?;
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());

    let mut outputs: Vec<String> = Vec::with_capacity(effective.len());
    let mut total_size_bytes: u64 = 0;

    resolve_named_destinations(&mut doc);
    for range in &effective {
        let picks: Vec<Pick> = (range.start..=range.end)
            .filter_map(|number| Some((*page_map.get(&number)?, 0)))
            .collect();
        let mut part = extract_pages(&doc, &picks)?;
        part.compress();

        let out_path = output_dir.join(format!("{stem}_p{}-{}.pdf", range.start, range.end));
        part.save(&out_path)?;
        drop(part);

        total_size_bytes += std::fs::metadata(&out_path)?.len();
        outputs.push(out_path.to_string_lossy().into_owned());
    }

    Ok(OpResult {
        total_pages: page_count,
        total_size_bytes,
        outputs,
    })
}
