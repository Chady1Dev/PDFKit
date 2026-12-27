"""Self-check: every visible character of a page is in the model exactly once."""

from collections import Counter
from typing import Dict, Iterator, List, Tuple

import pymupdf

from . import model
from .symbols import to_unicode
from .text import FLAGS

_IGNORED = set("-\u00ad•▪○□◦·")


def paragraphs_of(page: model.Page) -> Iterator[model.Paragraph]:
    for text in page.header + page.footer + page.free:
        yield text.paragraph
    for band in page.bands:
        for column in band.columns:
            for block in column.blocks:
                if isinstance(block, model.Table):
                    for cell in block.cells:
                        yield from cell.paragraphs
                else:
                    yield block


def model_text(page: model.Page) -> str:
    parts: List[str] = []
    for paragraph in paragraphs_of(page):
        parts += [r.text for r in paragraph.marker or []]
        parts += [line.text for line in paragraph.lines]
    return "".join(parts)


def letters(text: str) -> Counter:
    """How often every character occurs, without spaces, hyphens and bullets."""
    return Counter(c for c in text if not c.isspace() and c.isprintable() and c not in _IGNORED)


def compare_text(source: pymupdf.Page, page: model.Page) -> Tuple[Dict[str, int], Dict[str, int]]:
    """Characters that are missing in the model, and those that are there too often.

    Text the PDF prints twice (shadows) or hides shows up as missing; both are wanted.
    """
    text = []
    for block in source.get_text("rawdict", flags=FLAGS)["blocks"]:
        for line in block.get("lines", ()):
            for span in line["spans"]:
                if span["alpha"] >= 8 and span.get("char_flags", 16) & 48:
                    text += [to_unicode(c["c"], span["font"]) or "" for c in span["chars"]]
    wanted, found = letters("".join(text)), letters(model_text(page))
    # the letter o as a bullet becomes a real hollow bullet
    hollow = sum(1 for p in paragraphs_of(page) if p.marker and p.marker[0].text.strip() in ("◦", "○"))
    found["o"] += min(hollow, max(0, wanted["o"] - found["o"]))
    return dict(wanted - found), dict(found - wanted)
