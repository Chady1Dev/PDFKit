"""Small PDFs for the layout tests, drawn with PyMuPDF."""

import io
import os
import sys

_root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
if _root not in sys.path:
    sys.path.insert(0, _root)

import tests  # noqa: F401  (adds src-tauri/scripts to sys.path)

import pymupdf
from PIL import Image
from python_engine.layout.analyze import analyze_document
from python_engine.layout.check import compare_text
from python_engine.layout.model import Table

BLACK, GREY = (0, 0, 0), (0.85, 0.85, 0.85)
PROSE = ("The survey team reached the old station shortly after dawn and set up the measuring points before "
         "the wind turned. Nobody could explain why the third pump had stopped exactly at midnight, yet the "
         "notes were clear and every value was written down twice by hand in the same blue ink.").split()


def new_page(document=None, width=595, height=842):
    return (pymupdf.open() if document is None else document).new_page(width=width, height=height)


def put(page, x, y, text, size=11, font="helv", color=BLACK, right=None, center=None, **more):
    """Text at a baseline; right or center place it by its width."""
    width = pymupdf.get_text_length(text, font, size)
    if right is not None:
        x = right - width
    if center is not None:
        x = center - width / 2
    page.insert_text((x, y), text, fontsize=size, fontname=font, color=color, **more)
    return x + width


def prose(page, x, y, width, lines, size=11, font="helv", justify=False, pitch=1.3, indent=0.0):
    """Running text; returns the baseline after the last line. The last line is short."""
    words = iter(PROSE * 20)
    word = next(words)
    space = pymupdf.get_text_length(" ", font, size)
    for number in range(lines):
        start = x + (indent if number == 0 else 0)
        limit = width - (start - x) if number < lines - 1 else width * 0.5
        line, used = [], 0.0
        while used + pymupdf.get_text_length(word, font, size) <= limit:
            line.append(word)
            used += pymupdf.get_text_length(word, font, size) + space
            word = next(words)
        gap = space
        if justify and number < lines - 1:
            gap += (limit - used + space) / (len(line) - 1)
        for w in line:
            put(page, start, y, w, size, font)
            start += pymupdf.get_text_length(w, font, size) + gap
        y += pitch * size
    return y


def rule(page, x0, y, x1, width=0.7, color=BLACK):
    page.draw_line((x0, y), (x1, y), color=color, width=width)


def fill(page, x0, y0, x1, y1, color=GREY):
    page.draw_rect((x0, y0, x1, y1), color=None, fill=color)


def photo(width=80, height=60, mode="RGB", form="JPEG"):
    image = Image.new(mode, (width, height))
    image.putdata([(x * 3 % 256, y * 4 % 256, 120) + ((255,) if mode == "RGBA" else ())
                   for y in range(height) for x in range(width)])
    data = io.BytesIO()
    image.save(data, form)
    return data.getvalue()


def analyze(page_or_document):
    """The model pages of a PDF after saving and reading it again; text has to be complete."""
    document = page_or_document if isinstance(page_or_document, pymupdf.Document) else page_or_document.parent
    document = pymupdf.open("pdf", document.tobytes())
    pages = analyze_document(document).pages
    for number, page in enumerate(pages):
        missing, extra = compare_text(document[number], page)
        assert not missing and not extra, f"page {number + 1}: missing {missing}, extra {extra}"
    return pages


def blocks(page):
    return [b for band in page.bands for column in band.columns for b in column.blocks]


def paragraphs(page):
    return [b for b in blocks(page) if not isinstance(b, Table)]


def tables(page):
    return [b for b in blocks(page) if isinstance(b, Table)]


def text_of(paragraph):
    return " ".join(line.text.strip() for line in paragraph.lines)


def cell_texts(table):
    """Row lists with the text of every cell, by its first row and column."""
    rows = [[""] * len(table.col_widths) for _ in table.row_heights]
    for cell in table.cells:
        rows[cell.row][cell.col] = " ".join(text_of(p) for p in cell.paragraphs)
    return rows


def cell_at(table, row, col):
    return next(c for c in table.cells if c.row <= row < c.row + c.row_span and c.col <= col < c.col + c.col_span)
