"""
DOCX Converter Engine
Reads the pages into the shared layout model and writes them as an editable Word document.
100% offline and isolated from other format engines.
"""

from typing import List, Optional
from python_engine.common.errors import ConversionError, emit_error
from python_engine.common.input_validation import validate_input_pdf, validate_output_path
from python_engine.common.progress import emit_progress, emit_success


def convert_pdf_to_docx(
    input_pdf: str,
    output_docx: str,
    pages: Optional[List[int]] = None,
    **kwargs,
) -> int:
    """
    Converts a PDF into an editable Word document with the same pages, text flow, tables,
    pictures and headers. pages holds 0-based numbers.
    Returns 0 on success, non-zero on failure.
    """
    try:
        validate_input_pdf(input_pdf)
        validate_output_path(output_docx)

        import pymupdf
        from python_engine.layout.analyze import analyze_document
        from .writer import write_docx

        with pymupdf.open(input_pdf) as pdf:
            if pdf.needs_pass:
                raise ConversionError("PDF parola korumalı. Önce parolasını kaldırın.")
            total = len(pages) if pages else len(pdf)
            emit_progress(0, total, 0, "start")
            document = analyze_document(
                pdf, pages or None, lambda done, count: emit_progress(done, count, done * 70 // count, "parse")
            )
        write_docx(document, output_docx, lambda done: emit_progress(done, total, 70 + done * 28 // total, "write"))

        emit_progress(total, total, 100, "done")
        emit_success(output_docx)
        return 0

    except Exception as exc:
        emit_error(str(exc))
        return 1
