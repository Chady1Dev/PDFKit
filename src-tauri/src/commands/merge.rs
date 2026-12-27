use crate::error::PdfError;
use crate::load::load_pdf;
use crate::pagetree::Joiner;
use crate::types::OpResult;
use std::path::{Path, PathBuf};

/// Merges multiple PDFs into one. Every source keeps its internal page tree,
/// so inherited attributes such as the MediaBox survive; see [`Joiner`] for
/// what happens to bookmarks, form fields, layers and attachments.
///
/// Each source `Document` is dropped at the end of its loop iteration, so
/// peak memory stays close to "largest input + accumulated output".
#[tauri::command]
pub async fn merge_pdfs(inputs: Vec<String>, output: String) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let inputs: Vec<PathBuf> = inputs.into_iter().map(PathBuf::from).collect();
        merge_documents(&inputs, Path::new(&output))
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn merge_documents(inputs: &[PathBuf], output: &Path) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    if inputs.len() < 2 {
        return Err(PdfError::NotEnoughInputs(2));
    }

    let mut joiner = Joiner::new();
    for input in inputs {
        load_pdf(input).and_then(|source| joiner.append(source)).map_err(|error| error.in_file(input))?;
    }
    let total_pages = joiner.page_count() as u32;
    if total_pages == 0 {
        return Err(PdfError::EmptyOutput);
    }

    let mut target = joiner.finish();
    target.compress();
    target.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    Ok(result)
}
