"""From a PDF document to the layout model. Rules: docs/DONUSUM_KURALLARI.md."""

import logging
import re
from dataclasses import dataclass, field
from typing import Callable, List, Optional, Sequence, Set, Tuple

import pymupdf

from . import model
from .check import letters, model_text, paragraphs_of
from .fonts import FontBook
from .graphics import (Drawing, Painter, PictureStore, area, cluster, find_figures, inside, is_white, join,
                       line_families, paint_figure, read_drawings, read_pictures, read_shadings, render,
                       to_shape, touches)
from .marks import apply_highlights, apply_lines, drawn_bullets, opaque, visible
from .model import Box
from .paragraphs import Row, build_paragraphs, group_rows, make_row, simple_paragraph
from .regions import Item, Repeats, split_page
from .tables import Grid, aligned_grid, build_table, find_aligned, find_lined, find_ruled
from .text import Piece, mark_links, read_text

log = logging.getLogger(__name__)

CHUNK = 40  # pages kept in memory at a time; header, footer and fonts are compared within them


@dataclass
class _Draft:
    """A page after reading, before the text is put in order."""
    page: model.Page
    pieces: List[Piece] = field(default_factory=list)
    turned: List[Piece] = field(default_factory=list)
    labels: List[List[Piece]] = field(default_factory=list)
    grids: List[Grid] = field(default_factory=list)
    dividers: List[Box] = field(default_factory=list)
    panels: List[Box] = field(default_factory=list)  # boxes with text in them


def analyze_document(doc: pymupdf.Document, pages: Optional[List[int]] = None,
                     progress: Optional[Callable[[int, int], None]] = None) -> model.Document:
    """pages: 0-based numbers, all by default. progress(done, total) is called after every page."""
    if doc.is_encrypted:
        raise ValueError("The PDF is protected with a password")
    numbers = list(range(len(doc))) if pages is None else list(pages)
    book, repeats, words = FontBook(), Repeats(), set()
    source = _Source(doc)
    result: List[model.Page] = []
    for start in range(0, len(numbers), CHUNK):
        drafts = []
        for number in numbers[start:start + CHUNK]:
            draft = _read_page(source, number, book)
            repeats.add(draft.pieces, draft.page.height)
            _collect_words(draft.pieces, words)
            drafts.append(draft)
            if progress:
                progress(start + len(drafts), len(numbers))
        for draft in drafts:
            result.append(_arrange(draft, book, repeats, words))
    source.close()
    return model.Document(result, (doc.metadata or {}).get("title") or "")


class _Source:
    """Pages as displayed: rotation applied, form fields and annotations painted in."""

    def __init__(self, doc: pymupdf.Document) -> None:
        self.doc = doc
        self.baked: Optional[pymupdf.Document] = None
        self.stores = {}

    def page(self, number: int) -> Tuple[pymupdf.Page, PictureStore, List[Tuple[Box, str]]]:
        page = self.doc[number]
        links = []
        for link in page.get_links():
            if link.get("uri"):
                links.append((tuple(pymupdf.Rect(link["from"]) * page.rotation_matrix), link["uri"]))
        if self._has_marks(page):
            page = self._bake()[number]
        if page.rotation:
            page = _upright(page)
        document = page.parent
        store = self.stores.get(id(document))
        if store is None:
            store = PictureStore(document)
            if document is self.doc or document is self.baked:
                self.stores[id(document)] = store
        return page, store, links

    @staticmethod
    def _has_marks(page: pymupdf.Page) -> bool:
        if next(page.widgets(), None) is not None:
            return True
        return any(a.type[0] not in (pymupdf.PDF_ANNOT_LINK, pymupdf.PDF_ANNOT_POPUP) for a in page.annots())

    def _bake(self) -> pymupdf.Document:
        if self.baked is None:
            self.baked = pymupdf.open("pdf", self.doc.tobytes())
            self.baked.bake()
        return self.baked

    def close(self) -> None:
        if self.baked is not None:
            self.baked.close()


def _upright(page: pymupdf.Page) -> pymupdf.Page:
    """A page of its own with the rotation carried out, so that all positions are as displayed."""
    single = pymupdf.open()
    single.insert_pdf(page.parent, from_page=page.number, to_page=page.number, links=False, annots=False)
    single[0].set_rotation(0)
    result = pymupdf.open()
    target = result.new_page(width=page.rect.width, height=page.rect.height)
    target.show_pdf_page(target.rect, single, 0, rotate=-page.rotation)
    return target


def _collect_words(pieces: Sequence[Piece], words: Set[str]) -> None:
    """Whole words of the document, to tell a divided word from a real hyphen."""
    for piece in pieces:
        found = re.findall(r"\w{4,}", piece.text)
        words.update(w.lower() for w in found)


def _read_page(source: _Source, number: int, book: FontBook) -> _Draft:
    try:
        page, store, links = source.page(number)
        return _read(page, store, links, number, book)
    except Exception:
        log.exception("Page %d could not be analysed, it becomes a picture", number + 1)
        page = source.doc[number]
        draft = _Draft(model.Page(number + 1, page.rect.width, page.rect.height))
        _whole_page(draft.page, Painter(page, []))
        return draft


def _whole_page(result: model.Page, painter: Painter, zoom_dpi: float = 200.0) -> None:
    picture = render(painter, (0, 0, result.width, result.height), 0, False, True, zoom_dpi)
    if picture:
        result.pictures.append(picture)


def _read(page: pymupdf.Page, store: PictureStore, links: List[Tuple[Box, str]], number: int,
          book: FontBook) -> _Draft:
    width, height = page.rect.width, page.rect.height
    result = model.Page(number + 1, width, height)
    draft = _Draft(result)
    text = read_text(page, book)
    painter = Painter(page, [p.box for p in text.pieces] + [_reach(p) for p in text.turned])
    drawings, clips = read_drawings(page)
    drawings = _take_background(drawings + read_shadings(page), result)
    painter.paper = result.background or (255, 255, 255)
    pictures = _guard(read_pictures, [], page, painter, store, clips, drawings)

    hiding = opaque(pictures)
    pieces = visible(text.pieces, drawings, hiding)
    draft.turned = visible(text.turned, drawings, hiding)
    if not pieces and not draft.turned:
        # E2: nothing to edit, the page is one picture
        result.background = None
        if text.pieces or pictures or drawings or text.unknown:
            _whole_page(result, painter)
        return draft
    result.pictures = pictures
    book.measure_looks(page, pieces)
    mark_links(pieces, links)

    used = _guard(apply_lines, set(), pieces, drawings)
    drawings = [d for n, d in enumerate(drawings) if n not in used]
    bullets, used = _guard(drawn_bullets, ([], set()), pieces, drawings)
    drawings = [d for n, d in enumerate(drawings) if n not in used]
    pieces += bullets
    for find in (find_lined, find_ruled):
        grids, used, taken = _guard(find, ([], set(), set()), drawings, pieces, width * height)
        drawings = [d for n, d in enumerate(drawings) if n not in used]
        pieces = [p for p in pieces if id(p) not in taken]
        draft.grids += grids
    used = _guard(apply_highlights, set(), pieces, drawings)
    drawings = [d for n, d in enumerate(drawings) if n not in used]

    draft.dividers = [d.box for d in drawings if d.vertical and d.box[3] - d.box[1] > 0.2 * height]
    figures, simple = find_figures(drawings, width * height)
    boxes = []
    for figure in figures:
        picture = _guard(paint_figure, None, painter, figure)
        if picture:
            result.pictures.append(picture)
            if not figure.faint:
                boxes.append(figure.box)
    result.shapes = [to_shape(d) for d in simple]
    for box in _small_groups(text.unknown):
        picture = _guard(render, None, painter, box, max(p.z for p in pieces + draft.turned), True, True)
        if picture:
            result.pictures.append(picture)

    draft.panels = [d.box for d in simple if d.kind in ("rect", "round_rect")
                    and d.box[3] - d.box[1] > 24 and area(d.box) < 0.6 * width * height]
    draft.dividers += _between(draft.panels)
    boxes = _diagrams([b for b in boxes if area(b) < 0.5 * width * height], simple,
                      line_families(drawings), width * height)
    draft.pieces, draft.labels = _take_labels(pieces, boxes)
    result.pictures.sort(key=lambda p: p.z)
    return draft


def _guard(function, fallback, *args):
    """E1: a part that fails never takes the page with it."""
    try:
        return function(*args)
    except Exception:
        log.exception("%s failed", getattr(function, "__name__", "step"))
        return fallback


def _reach(piece: Piece) -> Box:
    half = (piece.box[2] - piece.box[0] + piece.size) / 2
    x, y = piece.centre
    return x - half, y - half, x + half, y + half


def _take_background(drawings: List[Drawing], result: model.Page) -> List[Drawing]:
    """Full page rectangles below everything else are the page colour."""
    rest = []
    page_area = result.width * result.height
    for d in drawings:
        if not rest and d.kind == "rect" and d.stroke is None and d.opacity > 0.98 \
                and area(d.box) > 0.97 * page_area:
            result.background = None if is_white(d.fill) else d.fill
            continue
        rest.append(d)
    if result.background is None:
        # white areas on white paper show nothing unless something lies below them
        kept: List[Drawing] = []
        for d in rest:
            if d.kind == "rect" and is_white(d.fill) and (d.stroke is None or is_white(d.stroke)) and not any(
                    area((max(k.box[0], d.box[0]), max(k.box[1], d.box[1]),
                          min(k.box[2], d.box[2]), min(k.box[3], d.box[3]))) > 0 for k in kept[-400:]):
                d.white_only = True
            kept.append(d)
        rest = kept
    return rest


def _small_groups(boxes: Sequence[Box]) -> List[Box]:
    """Neighbouring glyphs without a character as one picture."""
    result = []
    for group in cluster(boxes, 2.0):
        members = [boxes[i] for i in group]
        result.append((min(b[0] for b in members) - 0.5, min(b[1] for b in members) - 0.5,
                       max(b[2] for b in members) + 0.5, max(b[3] for b in members) + 0.5))
    return result


def _between(panels: Sequence[Box]) -> List[Box]:
    """The gaps between boxes that stand side by side divide columns."""
    result = []
    for a in panels:
        following = [b for b in panels if b[0] >= a[2] - 0.5 and b[0] - a[2] < 60
                     and min(a[3], b[3]) - max(a[1], b[1]) > 0.7 * max(a[3] - a[1], b[3] - b[1])]
        if following:
            b = min(following, key=lambda box: box[0])
            result.append((a[2], max(a[1], b[1]), b[0], min(a[3], b[3])))
    return result


def _diagrams(figures: List[Box], shapes: Sequence[Drawing], grids: List[Box], page_area: float
              ) -> List[Box]:
    """Areas of charts and of boxes joined by lines: their texts are labels, not paragraphs."""
    shapes = [d for d in shapes if d.kind == "line" or area(d.box) < 0.12 * page_area]
    boxes = figures + grids + [d.box for d in shapes]
    result = []
    for group in cluster(boxes, 1.5):
        members = [boxes[i] for i in group]
        drawn = sum(1 for i in group if i < len(figures))
        grid = sum(1 for i in group if len(figures) <= i < len(figures) + len(grids))
        areas = sum(1 for i in group if i >= len(figures) + len(grids)
                    and shapes[i - len(figures) - len(grids)].kind != "line")
        if not drawn and not (grid and areas >= 2) and not (len(members) >= 3 and areas >= 2):
            continue
        box = (min(b[0] for b in members), min(b[1] for b in members),
               max(b[2] for b in members), max(b[3] for b in members))
        if area(box) < 0.6 * page_area:
            result.append(box)
    return result


def _take_labels(pieces: List[Piece], boxes: Sequence[Box]) -> Tuple[List[Piece], List[List[Piece]]]:
    labels: List[List[Piece]] = []
    sizes = sorted(p.size for p in pieces for _ in range(1 + len(p.glyphs) // 10))
    usual = sizes[len(sizes) // 2] if sizes else 10.0
    for box in boxes:
        if min(box[2] - box[0], box[3] - box[1]) < 3 * usual:
            continue  # an icon or a rule
        own = [p for p in pieces if inside((p.box[0], p.baseline - 0.5 * p.size, p.box[2], p.baseline), box, 3.0)]
        lengths = sorted(len(p.glyphs) for p in own)
        if own and (lengths[len(lengths) // 2] > 32 or sum(area(p.box) for p in own) > 0.4 * area(box)):
            continue
        # axis values, legend and names of arrows stand close around the drawing
        reach = box
        taken = {id(p) for p in own}
        for _ in range(3):
            found = False
            for p in pieces:
                near = 1.6 * p.size
                if id(p) in taken or len(p.glyphs) > 14 or p.size > 1.05 * usual \
                        or p.glyphs[0].char in "•▪" or p.glyphs[0].style.bold:
                    continue
                if inside(p.box, (reach[0] - 6 * p.size, reach[1] - near, reach[2] + 6 * p.size, reach[3] + near)) \
                        and touches(p.box, reach, near):
                    taken.add(id(p))
                    own.append(p)
                    reach = join(reach, p.box)
                    found = True
            if not found:
                break
        if not own:
            continue
        pieces = [p for p in pieces if id(p) not in taken]
        tight = [(p.box[0], p.box[1] + 0.1 * p.size, p.box[2], p.box[3]) for p in own]
        labels += [[own[i] for i in group] for group in cluster(tight, 0.25 * own[0].size)]
    return pieces, labels


# --- second pass: order of the text ---

def _arrange(draft: _Draft, book: FontBook, repeats: Repeats, words: Set[str]) -> model.Page:
    page = draft.page
    header, footer, pieces = repeats.split(draft.pieces, page.height) \
        if draft.pieces else ([], [], [])
    page.header = _free_texts(header, book, words)
    page.footer = _free_texts(footer, book, words)
    for group in draft.labels:
        page.free += _free_texts(group, book, words)
    try:
        page.bands, over = _bands(pieces, draft, book, words)
    except Exception:
        log.exception("Page %d: no order found, every line keeps its place", page.number)
        page.bands, over = [], pieces + [p for g in draft.grids for c in g.cells for p in c.pieces]
    for piece in over:
        page.free.append(_free_text(piece, book))
    for piece in draft.turned:
        page.free.append(_free_text(piece, book))
    for piece in _lost(draft, page):
        log.warning("Page %d: a line had no place and keeps its position", page.number)
        page.free.append(_free_text(piece, book))
    return page


def _lost(draft: _Draft, page: model.Page) -> List[Piece]:
    """No text may disappear: pieces that did not reach the model."""
    wanted = draft.pieces + [p for g in draft.labels for p in g] + [p for g in draft.grids for c in g.cells
                                                                   for p in c.pieces]
    if letters("".join(p.text for p in wanted + draft.turned)) <= letters(model_text(page)):
        return []
    lines = [line for paragraph in paragraphs_of(page) for line in paragraph.lines]
    markers = [(p.marker_x, p.lines[0].baseline) for p in paragraphs_of(page) if p.marker]

    def is_there(piece: Piece) -> bool:
        if any(abs(x - piece.box[0]) < 1 and abs(y - piece.baseline) < 3 for x, y in markers):
            return True
        return any(abs(line.baseline - piece.baseline) < 0.6 * piece.size
                   and line.box[0] - 1 <= piece.box[0] and piece.box[2] <= line.box[2] + 1 for line in lines)

    return [p for p in wanted if not is_there(p)]


def _free_text(piece: Piece, book: FontBook) -> model.FreeText:
    paragraph = simple_paragraph(piece, book)
    behind = piece.angle != 0 and abs(piece.angle % 90) > 2 and piece.size > 18 \
        or piece.glyphs[0].style.opacity < 0.6 and piece.size > 18
    return model.FreeText(paragraph, paragraph.box, piece.angle, behind, piece.z)


def _free_texts(pieces: List[Piece], book: FontBook, words: Set[str]) -> List[model.FreeText]:
    """Pieces outside of the flow, near ones as one paragraph."""
    result = []
    if not pieces:
        return result
    rows, over = group_rows(pieces)
    left = min(p.box[0] for p in pieces)
    right = max(p.box[2] for p in pieces)
    lines = [make_row(r, right) for r in rows]
    z = max(p.z for p in pieces)
    for paragraph in build_paragraphs(lines, (left, 0.0, right, 0.0), book, words):
        result.append(model.FreeText(paragraph, paragraph.box, z=z))
    result += [_free_text(p, book) for p in over]
    return result


def _aligned(rows: List[Row], edges: List[float], column: Box, page: model.Page) -> Grid:
    grid, lines = aligned_grid(rows, edges, column, page.shapes)
    page.shapes = [s for s in page.shapes if not any(s is line for line in lines)]
    return grid


def _bands(pieces: List[Piece], draft: _Draft, book: FontBook, words: Set[str]
           ) -> Tuple[List[model.Band], List[Piece]]:
    pictures = [p.box for p in draft.page.pictures if not p.is_drawing or area(p.box) > 2500]
    layout = _Layout(book, words, pictures, draft.panels, draft.page)
    rows, over = group_rows(pieces)
    items = [Item(p.box, p.size, piece=p) for row in rows for p in row]
    # a table over the full width is found before columns could cut it
    if len(rows) >= 3:
        right = max(p.box[2] for p in pieces)
        lines = [make_row(r, tabular=True) for r in rows]
        left = min(r.left for r in lines)
        for first, last, edges in find_aligned(lines, draft.panels):
            if lines[first].x1 - lines[first].x0 < 0.5 * (right - left):
                continue
            grid = _aligned(lines[first:last], edges, (left, 0.0, right, 0.0), draft.page)
            inner = {id(p) for r in rows[first:last] for p in r}
            items = [i for i in items if id(i.piece) not in inner]
            items.append(Item(grid.box, lines[first].size, grid=grid))
    items += [Item(g.box, 10.0, grid=g) for g in draft.grids]
    if not items:
        return [], over
    left = min(i.box[0] for i in items)
    right = max(i.box[2] for i in items)
    bands = []
    reach = 0.0
    for strip in split_page(items, left, right, draft.dividers, draft.panels):
        columns = []
        for box, members in strip.columns:
            blocks, extra = _blocks(members, box, layout)
            over += extra
            columns.append(model.Column(box, blocks))
        top = max(reach, min(c.box[1] for c in columns))
        bottom = max(top, max(c.box[3] for c in columns))
        reach = bottom
        bands.append(model.Band((left, top, right, bottom), columns))
    return bands, over


@dataclass
class _Layout:
    """What the paragraphs of a page need to know."""
    book: FontBook
    words: Set[str]
    pictures: List[Box]
    panels: List[Box]
    page: model.Page


def _blocks(items: List[Item], column: Box, layout: _Layout) -> Tuple[List[model.Block], List[Piece]]:
    """Paragraphs and tables of one column from top to bottom."""
    book, words = layout.book, layout.words
    grids = sorted((i.grid for i in items if i.grid is not None), key=lambda g: g.box[1])
    pieces = [i.piece for i in items if i.piece is not None]
    blocks: List[model.Block] = []
    over: List[Piece] = []
    groups: List[List[Piece]] = [[] for _ in range(len(grids) + 1)]
    for piece in pieces:
        middle = piece.baseline - 0.3 * piece.size
        if any(g.box[1] < middle < g.box[3] for g in grids):
            over.append(piece)  # beside a table
            continue
        groups[sum(1 for g in grids if g.box[3] <= middle)].append(piece)

    def add_text(rows: list) -> None:
        blocks.extend(build_paragraphs(rows, column, book, words, layout.pictures))

    def add_table(grid: Grid) -> None:
        table, extra = build_table(grid, book, words)
        blocks.append(table)
        over.extend(extra)

    for number, group in enumerate(groups):
        if group:
            rows, extra = group_rows(group)
            over += extra
            lines = [make_row(r, column[2]) for r in rows]
            loose = [make_row(r, tabular=True) for r in rows]
            start = 0
            for first, last, edges in find_aligned(loose, layout.panels):
                add_text(lines[start:first])
                add_table(_aligned(loose[first:last], edges, column, layout.page))
                start = last
            add_text(lines[start:])
        if number < len(grids):
            add_table(grids[number])
    return blocks, over
