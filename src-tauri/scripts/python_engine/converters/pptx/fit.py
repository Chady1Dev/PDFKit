"""
PowerPoint has no horizontal letter scale. Where the standard font is much wider or narrower than
the one in the PDF, letter spacing alone would push the letters into each other or tear the words
apart; a slightly smaller or larger size takes over a part of it (F4).
"""

import math
from collections import defaultdict
from typing import Dict, Iterator, List, Tuple

from python_engine.layout.fonts import MAX_SPACING, text_width
from python_engine.layout.model import Document, Page, Paragraph, Run

TIGHT, LOOSE = -0.02, 0.04  # spacing in font sizes that still looks normal
MIN_FACTOR, MAX_FACTOR = 0.8, 1.08

Style = Tuple[str, float, bool, bool]


def page_paragraphs(page: Page) -> Iterator[Paragraph]:
    for band in page.bands:
        for column in band.columns:
            for block in column.blocks:
                if isinstance(block, Paragraph):
                    yield block
                else:
                    for cell in block.cells:
                        yield from cell.paragraphs
    for free in page.header + page.footer + page.free:
        yield free.paragraph


def _style(run: Run) -> Style:
    return run.font, run.size, run.bold, run.italic


def _measure(run: Run, size: float) -> Tuple[float, int]:
    text = run.text.lstrip("\t")
    return text_width(text, run.font, size, run.bold, run.italic), len(text)


def _uneasy(p: Paragraph) -> Dict[Tuple[Style, float], List[Tuple[Run, float, int]]]:
    """The runs whose letters are on average too close or too far apart, by style and limit."""
    groups = defaultdict(list)
    for line in p.lines:
        for run in line.runs:
            if run.text.strip() and not (run.superscript or run.subscript):
                groups[_style(run)].append((run, *_measure(run, run.size)))
    result = {}
    for style, runs in groups.items():
        size, count = style[1], sum(n for _, _, n in runs)
        average = sum(r.spacing_only * n for r, _, n in runs) / count / size
        # Beyond the limit of the analysis the PDF itself spaces its letters, that has to stay
        spaced = any(r.spacing > MAX_SPACING * size + 0.03 for r, _, _ in runs)
        if average < TIGHT:
            result[style, TIGHT] = runs
        elif average > LOOSE and not spaced:
            result[style, LOOSE] = runs
    return result


def relax_spacing(document: Document) -> None:
    """Gives such text another size, the same one for a style in the whole document."""
    found = [_uneasy(p) for page in document.pages for p in page_paragraphs(page)]
    totals = defaultdict(lambda: [0.0, 0.0])
    for groups in found:
        for key, runs in groups.items():
            totals[key][0] += sum(width + r.spacing_only * n for r, width, n in runs)
            totals[key][1] += sum(width + key[1] * r.size * n for r, width, n in runs)
    sizes = {}
    for (style, limit), (target, width) in totals.items():
        factor = max(MIN_FACTOR, min(MAX_FACTOR, target / width)) if width > 0 else 1.0
        sizes[style, limit] = max(1.0, math.floor(style[1] * factor * 2 + 0.5) / 2)
    for groups in found:
        for key, runs in groups.items():
            for run, width, count in runs:
                target = width + run.spacing_only * count
                run.size = sizes[key]
                run.spacing_only = round((target - _measure(run, run.size)[0]) / count, 2)
    # Numbers in front of the text keep its size
    for page in document.pages:
        for p in page_paragraphs(page):
            for run in p.marker or []:
                run.size = min(run.size, max((r.size for line in p.lines for r in line.runs), default=run.size))
