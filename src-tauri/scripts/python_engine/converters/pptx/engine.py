"""
PPTX Converter Engine
Writes the page model of layout/analyze.py as slides, one per page (100% offline).
The rules are in docs/DONUSUM_KURALLARI.md.
"""

from collections import Counter
from typing import List, Optional, Tuple

from python_engine.common.errors import emit_error
from python_engine.common.input_validation import validate_input_pdf, validate_output_path
from python_engine.common.progress import clean_xml_text, emit_progress, emit_success
from python_engine.layout.model import Document, Page

MIN_SLIDE, MAX_SLIDE = 72.0, 4032.0  # PowerPoint allows slides of 1 to 56 inches


def convert_pdf_to_pptx(
    input_pdf: str,
    output_pptx: str,
    pages: Optional[List[int]] = None,
    **kwargs,
) -> int:
    """
    Converts PDF pages (0-based indices, all when None) to a PowerPoint presentation.
    Returns 0 on success, non-zero on error.
    """
    try:
        validate_input_pdf(input_pdf)
        validate_output_path(output_pptx)

        import pymupdf

        from python_engine.layout.analyze import analyze_document

        def report(done: int, total: int) -> None:
            emit_progress(done, total, int(done / max(1, total) * 95), "pptx_page")

        with pymupdf.open(input_pdf) as pdf:
            wanted = range(len(pdf)) if pages is None else pages
            wanted = [n for n in wanted if 0 <= n < len(pdf)]
            total = len(wanted)
            emit_progress(0, total, 0, "start")
            document = analyze_document(pdf, wanted, report)
        write_presentation(document, output_pptx)

        emit_progress(total, total, 100, "done")
        emit_success(output_pptx)
        return 0

    except Exception as exc:
        emit_error(str(exc))
        return 1


def slide_size(pages: List[Page]) -> Tuple[float, float]:
    """A presentation has one slide size: that of most pages, the first one when equal."""
    if not pages:
        return 960.0, 540.0
    sizes = Counter((round(p.width, 1), round(p.height, 1)) for p in pages)
    width, height = sizes.most_common(1)[0][0]
    width, height = max(1.0, width), max(1.0, height)
    scale = min(1.0, MAX_SLIDE / max(width, height))
    scale = max(scale, min(MIN_SLIDE / min(width, height), MAX_SLIDE / max(width, height)))
    return max(MIN_SLIDE, width * scale), max(MIN_SLIDE, height * scale)


def write_presentation(document: Document, output_pptx: str) -> None:
    """Writes the document model to a file."""
    from pptx import Presentation

    from .fit import relax_spacing
    from .slide import SlideWriter, moved_page
    from .text import emu

    relax_spacing(document)
    presentation = Presentation()
    width, height = slide_size(document.pages)
    presentation.slide_width, presentation.slide_height = emu(width), emu(height)
    blank = presentation.slide_layouts[6]
    for page in document.pages:
        slide = presentation.slides.add_slide(blank)
        scale = min(width / max(1.0, page.width), height / max(1.0, page.height))
        dx, dy = (width - page.width * scale) / 2, (height - page.height * scale) / 2
        if abs(scale - 1) > 0.002 or abs(dx) > 0.5 or abs(dy) > 0.5:
            page = moved_page(page, scale, dx, dy)
        SlideWriter(slide, page).write()
    presentation.core_properties.title = clean_xml_text(document.title)[:255]
    presentation.save(output_pptx)
