"""Text of a page: from PyMuPDF characters to clean pieces of one baseline."""

import math
import re
from collections import Counter
from dataclasses import dataclass, field
from typing import Dict, List, NamedTuple, Optional, Tuple

import pymupdf

from .fonts import FontBook
from .model import Box, Color
from .symbols import to_unicode

FLAGS = (pymupdf.TEXT_PRESERVE_WHITESPACE | pymupdf.TEXT_MEDIABOX_CLIP
         | getattr(pymupdf, "TEXT_COLLECT_STYLES", 0))
_FILLED, _STROKED, _BOLD = 16, 32, 8
_SPACES = " \u00a0\u1680\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a\u202f\u205f\u3000\t"
_DROP = re.compile("[\x00-\x08\x0a-\x1f\x7f-\x9f\u200b\u200e\u200f\u2028\u2029\ufeff\ud800-\udfff]")
UNKNOWN = "\ufffd"  # a glyph without a character; becomes a picture


class Style(NamedTuple):
    font: str  # name in the PDF
    size: float
    color: Color
    opacity: float = 1.0
    bold: bool = False  # bold by drawing twice or by an outline
    superscript: bool = False
    underline: bool = False
    strike: bool = False
    link: Optional[str] = None
    highlight: Optional[Color] = None


class Glyph(NamedTuple):
    char: str
    x0: float
    x1: float
    y: float  # baseline
    style: Style


@dataclass
class Piece:
    """Glyphs that follow each other on one baseline."""
    glyphs: List[Glyph]
    z: int = 0
    angle: float = 0.0
    centre: Tuple[float, float] = (0.0, 0.0)  # only for turned text
    box: Box = field(init=False)
    baseline: float = field(init=False)
    size: float = field(init=False)

    def __post_init__(self) -> None:
        self.update()

    def update(self) -> None:
        glyphs = self.glyphs
        sizes = Counter()
        for g in glyphs:
            sizes[(round(g.style.size, 1), round(g.y, 1))] += 1
        (self.size, self.baseline), _ = sizes.most_common(1)[0]
        self.box = (min(g.x0 for g in glyphs), self.baseline - 0.9 * self.size,
                    max(g.x1 for g in glyphs), self.baseline + 0.21 * self.size)

    @property
    def text(self) -> str:
        return "".join(g.char for g in self.glyphs)


@dataclass
class PageText:
    pieces: List[Piece]  # horizontal
    turned: List[Piece]
    unknown: List[Box]  # places of glyphs that need a picture
    invisible: int = 0  # number of characters that are not painted


def _rgb(value: int) -> Color:
    return (value >> 16) & 255, (value >> 8) & 255, value & 255


def _paint_order(page: pymupdf.Page) -> Dict[Tuple[int, int], int]:
    order = {}
    for span in page.get_texttrace():
        if span["type"] == 3:
            continue
        number = span["seqno"]
        for char in span["chars"]:
            order[(round(char[2][0] * 2), round(char[2][1] * 2))] = number
    return order


def read_text(page: pymupdf.Page, book: FontBook) -> PageText:
    order = _paint_order(page)
    result = PageText([], [], [])
    data = page.get_text("rawdict", flags=FLAGS)
    width, height = page.rect.width, page.rect.height
    for block in data["blocks"]:
        for line in block.get("lines", ()):
            dx, dy = line["dir"]
            level = abs(dy) < 0.01 and dx > 0
            glyphs: List[Glyph] = []
            advances: List[Tuple[float, float, float]] = []
            orders = Counter()
            synthetic = set()
            for span in line["spans"]:
                char_flags = span.get("char_flags", _FILLED)
                if not char_flags & (_FILLED | _STROKED) and "char_flags" in span:
                    if not _all_synthetic(span):
                        result.invisible += sum(1 for c in span["chars"] if c["c"].strip())
                        continue
                if span["alpha"] < 8:
                    result.invisible += sum(1 for c in span["chars"] if c["c"].strip())
                    continue
                name, size = span["font"], span["size"]
                bold = bool(char_flags & _BOLD) and not span["flags"] & pymupdf.TEXT_FONT_BOLD
                if char_flags & _FILLED and char_flags & _STROKED:
                    bold = True
                style = Style(name, size, _rgb(span["color"]), round(span["alpha"] / 255, 2), bold,
                              bool(span["flags"] & pymupdf.TEXT_FONT_SUPERSCRIPT))
                book.flags[name][span["flags"] & ~1] += len(span["chars"])
                for item in span["chars"]:
                    ox, oy = item["origin"]
                    x0, y0, x1, y1 = item["bbox"]
                    char = item["c"]
                    if char in _SPACES:
                        char = " "
                    elif _DROP.match(char):
                        continue
                    else:
                        mapped = to_unicode(char, name)
                        if mapped is None:
                            if x1 > x0 and _inside((x0, y0, x1, y1), width, height):
                                result.unknown.append((x0, y0, x1, y1))
                            continue
                        char = mapped
                    number = order.get((round(ox * 2), round(oy * 2)))
                    if number is not None and char != " ":
                        orders[number] += 1
                    if item.get("synthetic"):
                        synthetic.add(len(glyphs))
                    if level:
                        if size > 0 and char != " ":
                            book.add(name, 0, char, (x1 - ox) / size)
                        glyphs.append(Glyph(char, ox if ox < x1 else x0, x1, oy, style))
                    else:
                        glyphs.append(Glyph(char, ox, oy, 0.0, style))
                        advances.append((x0, y0, x1, y1))
            if not any(g.char != " " for g in glyphs):
                continue
            # a soft hyphen that is painted is a hyphen; at the end it may divide a word
            last = max(i for i, g in enumerate(glyphs) if g.char != " ")
            glyphs = [g._replace(char="-") if g.char == "\u00ad" and i != last else g
                      for i, g in enumerate(glyphs)]
            z = max(orders, key=lambda n: (orders[n], n), default=0)  # single letters of other texts may share a place
            if level:
                glyphs = _clean_spaces(glyphs, synthetic)
                piece = Piece(glyphs, z)
                if _inside(piece.box, width, height):
                    result.pieces.append(piece)
            else:
                piece = _turned_piece(glyphs, advances, dx, dy, z)
                result.turned.append(piece)
    result.pieces = _without_shadows(result.pieces)
    return result


def _all_synthetic(span: dict) -> bool:
    return all(c.get("synthetic") for c in span["chars"])


def _inside(box: Box, width: float, height: float) -> bool:
    return box[2] > 0 and box[3] > 0 and box[0] < width and box[1] < height


def _clean_spaces(glyphs: List[Glyph], synthetic: set) -> List[Glyph]:
    """Trim, and remove spaces that only stand for kerning or letter spacing."""
    solid = [i for i, g in enumerate(glyphs) if g.char != " "]
    # letters set apart one by one: every second glyph is a space MuPDF made up
    letters = len(solid)
    if letters >= 4 and len(synthetic) >= 0.7 * (letters - 1):
        gaps = [glyphs[b].x0 - glyphs[a].x1 for a, b in zip(solid, solid[1:])]
        middle = sorted(gaps)[len(gaps) // 2]
        kept = []
        for k, i in enumerate(solid):
            if k and gaps[k - 1] > 1.8 * max(middle, 0.05 * glyphs[i].style.size):
                kept.append(Glyph(" ", glyphs[solid[k - 1]].x1, glyphs[i].x0, glyphs[i].y,
                                  glyphs[i].style))
            kept.append(glyphs[i])
        return kept
    result = []
    for i in range(solid[0], solid[-1] + 1):
        glyph = glyphs[i]
        if glyph.char == " " and i in synthetic:
            before, after = result[-1], glyphs[i + 1]
            if after.x0 - before.x1 < 0.1 * glyph.style.size:
                continue
        if result and glyph.char == " ":
            # a space reaches to the next glyph
            following = next(g for g in glyphs[i + 1:] if True)
            glyph = glyph._replace(x0=result[-1].x1, x1=max(result[-1].x1, following.x0))
        result.append(glyph)
    return result


def _turned_piece(glyphs: List[Glyph], boxes: List[Box], dx: float, dy: float, z: int) -> Piece:
    """Lay the glyphs flat; the centre stays where it is on the page."""
    angle = math.degrees(math.atan2(dy, dx))
    size = glyphs[0].style.size
    along = [g.x0 * dx + g.x1 * dy for g in glyphs]
    # the last advance: the box of a turned glyph is wider than the glyph itself
    x0, y0, x1, y1 = boxes[-1]
    height = size * 1.1
    spread = abs(dx) if abs(dx) > abs(dy) else abs(dy)
    extent = (x1 - x0) if abs(dx) > abs(dy) else (y1 - y0)
    last = max(0.1 * size, (extent - height * math.sqrt(max(0.0, 1 - spread * spread))) / spread)
    ends = along[1:] + [along[-1] + last]
    start = along[0]
    ox, oy = glyphs[0].x0, glyphs[0].x1
    length = ends[-1] - start
    # middle of the line box, 0.35 of the size above the baseline
    up = 0.345 * size
    centre = (ox + dx * length / 2 + dy * up, oy + dy * length / 2 - dx * up)
    left, base = centre[0] - length / 2, centre[1] + up
    flat = [Glyph(g.char, left + a - start, left + b - start, base, g.style)
            for g, a, b in zip(glyphs, along, ends)]
    while flat and flat[-1].char == " ":
        flat.pop()
    while flat and flat[0].char == " ":
        flat.pop(0)
    return Piece(flat, z, round(angle, 1), centre)


def _without_shadows(pieces: List[Piece]) -> List[Piece]:
    """The same text printed twice with a small shift counts once; the upper one stays."""
    seen: Dict[str, List[Piece]] = {}
    dropped = set()
    for piece in pieces:
        for other in seen.get(piece.text, ()):
            near = max(1.0, 0.15 * piece.size)
            if (abs(other.box[0] - piece.box[0]) < near and abs(other.baseline - piece.baseline) < near
                    and abs(other.size - piece.size) < 0.1 * piece.size and id(other) not in dropped):
                dropped.add(id(other if other.z <= piece.z else piece))
        seen.setdefault(piece.text, []).append(piece)
    return [p for p in pieces if id(p) not in dropped]


def split_piece(piece: Piece, edges: List[float]) -> List[Piece]:
    """Cut a piece at x positions, for text that runs through several table cells."""
    parts: Dict[int, List[Glyph]] = {}
    for glyph in piece.glyphs:
        middle = (glyph.x0 + glyph.x1) / 2
        parts.setdefault(sum(1 for e in edges if e <= middle), []).append(glyph)
    if len(parts) == 1:
        return [piece]
    result = []
    for key in sorted(parts):
        glyphs = trim(parts[key])
        if glyphs:
            result.append(Piece(glyphs, piece.z))
    return result


def trim(glyphs: List[Glyph]) -> List[Glyph]:
    start, end = 0, len(glyphs)
    while start < end and glyphs[start].char == " ":
        start += 1
    while end > start and glyphs[end - 1].char == " ":
        end -= 1
    return glyphs[start:end]


def mark_links(pieces: List[Piece], links: List[Tuple[Box, str]]) -> None:
    for (x0, y0, x1, y1), uri in links:
        for piece in pieces:
            box = piece.box
            middle = piece.baseline - 0.3 * piece.size
            if box[2] < x0 or box[0] > x1 or not y0 - 1 <= middle <= y1 + 1:
                continue
            piece.glyphs = [
                g._replace(style=g.style._replace(link=uri))
                if x0 - 0.5 <= (g.x0 + g.x1) / 2 <= x1 + 0.5 else g for g in piece.glyphs]
