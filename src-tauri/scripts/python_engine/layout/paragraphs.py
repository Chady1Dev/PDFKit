"""Pieces of text to rows, rows to paragraphs (M1-M5)."""

import re
from collections import Counter
from dataclasses import dataclass
from typing import List, Optional, Sequence, Set, Tuple

from .fonts import (ASCENT, DESCENT, MONO, Face, Fit, FontBook, advance, fit_width, round_size, text_width)
from .model import Box, Line, Paragraph, Run
from .text import Glyph, Piece, trim

_BULLETS = "☐☑☒•‣◦●○■□▪▫◆◇►▶➢➤➔✓✔✗✘❖·∙⁃★☆❑❒◻⬧→"
_BULLET = re.compile(rf"[{_BULLETS}]$|[-–—*]$|o$")
_NUMBER = re.compile(r"\(?(\d{1,3}|[A-Za-z]|[ivxIVX]{1,5})[.)]$|\[\d{1,3}\]$|(\d{1,2}\.){1,4}\d{0,2}$")
_LEADER = re.compile(r"(\.{4,}|(\. ){4,}|…{2,}|_{4,})\s*[\divxlc]*$")  # a line of a table of contents
_HYPHENS = "-\u2010\u00ad"


@dataclass
class Row:
    """All text of one baseline within a column."""
    segments: List[List[Glyph]]  # split where a tab is needed
    marker: Optional[List[Glyph]] = None
    weak: bool = False  # the marker counts only when the next line hangs under the text
    weak_split: Optional[tuple] = None
    z: int = 0

    def __post_init__(self) -> None:
        self.update()

    def update(self) -> None:
        glyphs = [g for s in self.segments for g in s]
        sizes, bases, bold = Counter(), Counter(), 0
        for g in glyphs:
            if g.char != " ":
                sizes[round(g.style.size, 1)] += 1
        self.size = sizes.most_common(1)[0][0]
        for g in glyphs:
            if g.char != " " and abs(g.style.size - self.size) < 0.06:
                bases[round(g.y, 1)] += 1
        self.base = bases.most_common(1)[0][0]
        self.x0, self.x1 = glyphs[0].x0, glyphs[-1].x1
        self.glyphs = glyphs

    @property
    def text(self) -> str:
        return "".join(g.char for g in self.glyphs)

    @property
    def left(self) -> float:
        return self.marker[0].x0 if self.marker else self.x0


def group_rows(pieces: Sequence[Piece]) -> Tuple[List[List[Piece]], List[Piece]]:
    """Pieces that share a baseline; pieces printed over other text come back separately."""
    rows: List[List[Piece]] = []
    over: List[Piece] = []
    for piece in sorted(pieces, key=lambda p: (-len(p.glyphs), p.baseline)):
        target = None
        clash = False
        for row in rows:
            near = [p for p in row if _same_row(p, piece)]
            if not near:
                if any(_covers(p, piece) for p in row):
                    clash = True
                continue
            if any(_overlap(p.box, piece.box) > 0.25 * min(_width(p), _width(piece)) for p in row):
                clash = True
                continue
            target = row
        if clash and target is None:
            over.append(piece)
        elif target is not None:
            target.append(piece)
        else:
            rows.append([piece])
    for row in rows:
        row.sort(key=lambda p: p.box[0])
    rows.sort(key=lambda r: (max(r, key=lambda p: len(p.glyphs)).baseline, r[0].box[0]))
    return rows, over


def _width(piece: Piece) -> float:
    return max(0.1, piece.box[2] - piece.box[0])


def _overlap(a: Box, b: Box) -> float:
    return min(a[2], b[2]) - max(a[0], b[0])


def _covers(a: Piece, b: Piece) -> bool:
    """Real collision of the letters, not only of the line boxes."""
    if _overlap(a.box, b.box) < 0.3 * min(_width(a), _width(b)):
        return False
    top = max(a.baseline - 0.7 * a.size, b.baseline - 0.7 * b.size)
    bottom = min(a.baseline, b.baseline)
    return bottom - top > 0.45 * min(a.size, b.size)


def _same_row(a: Piece, b: Piece) -> bool:
    small, large = sorted((a, b), key=lambda p: p.size)
    difference = abs(a.baseline - b.baseline)
    if difference <= 0.25 * small.size:
        return True
    # super- and subscripts, small capitals and icons beside a line
    if small.size < 0.85 * large.size and difference < 0.5 * large.size:
        gap = max(a.box[0], b.box[0]) - min(a.box[2], b.box[2])
        return gap < 0.6 * large.size or difference < 0.3 * large.size
    return False


def make_row(pieces: List[Piece], right: Optional[float] = None, tabular: bool = False) -> Row:
    """Join the pieces of one baseline; wide gaps become tabs, stretched spaces stay spaces.

    tabular: every wide gap counts, for the search for tables.
    """
    main = max(pieces, key=lambda p: (p.size > 0, len(p.glyphs)))
    stretched = not tabular and _is_stretched(pieces, right)
    segments: List[List[Glyph]] = []
    for piece in pieces:
        glyphs = piece.glyphs
        shift = main.baseline - piece.baseline
        if not segments:
            segments.append(_snap(glyphs, main, shift))
            continue
        last = segments[-1][-1]
        gap = glyphs[0].x0 - last.x1
        size = min(piece.size, main.size)
        if gap > (0.95 if not stretched else 6) * size:
            segments.append(_snap(glyphs, main, shift))
            continue
        if gap > 0.12 * size:
            segments[-1].append(Glyph(" ", last.x1, glyphs[0].x0, last.y, last.style))
            if gap > 0.5 * size:
                glyphs = _snap(glyphs, main, shift)
        segments[-1].extend(glyphs)
    row = Row(segments, z=max(p.z for p in pieces))
    _find_marker(row)
    return row


def _snap(glyphs: List[Glyph], main: Piece, shift: float) -> List[Glyph]:
    """A piece on its own is not a superscript only because it sits a little higher."""
    if shift and abs(shift) <= 0.25 * main.size:
        return [g._replace(y=g.y + shift) for g in glyphs]
    return list(glyphs)


def _is_stretched(pieces: List[Piece], right: Optional[float]) -> bool:
    """Whether the gaps are the spaces of a justified line: all alike and filling the column."""
    gaps = []
    for a, b in zip(pieces, pieces[1:]):
        gaps.append(b.box[0] - a.box[2])
    glyphs = [g for p in pieces for g in p.glyphs]
    if gaps and _NUMBER.match(pieces[0].text) or _BULLET.match(pieces[0].text):
        gaps = gaps[1:]
        glyphs = [g for p in pieces[1:] for g in p.glyphs]
    if not gaps:
        return False
    if sum(1 for p in pieces if any(c.isdigit() for c in p.text)) > 0.5 * len(pieces):
        return False  # numbers side by side are values
    inner = [g.x1 - g.x0 for g in glyphs if g.char == " "]
    every = [g for g in gaps + inner if g > 0]
    if right is not None and right - pieces[-1].box[2] > 0.6 * pieces[-1].size:
        return False
    if len(every) < 2:
        return right is not None and gaps[0] < 2.2 * pieces[0].size
    return max(every) < 1.7 * min(every) + 1 or max(gaps) < 1.6 * pieces[0].size and len(every) > 2


def _find_marker(row: Row) -> None:
    first = row.segments[0]
    end = next((i for i, g in enumerate(first) if g.char == " "), len(first))
    word = "".join(g.char for g in first[:end])
    if len(word) > 9:
        return
    bullet, number = _BULLET.match(word), _NUMBER.match(word)
    if not bullet and not number:
        return
    size = first[0].style.size
    if end == len(first):
        if len(row.segments) < 2:
            return
        gap = row.segments[1][0].x0 - first[-1].x1
        if gap > 5 * size:
            return
        rest = row.segments[1:]
    else:
        start = next(i for i in range(end, len(first)) if first[i].char != " ")
        gap = first[start].x0 - first[end - 1].x1
        rest = [first[start:]] + row.segments[1:]
        if word == "o" and gap < 0.6 * size:
            return
        if gap < (0.45 * size if number or word in "-–—*" else 0.2 * size):
            row.weak = True
    marker = first[:end]
    if word == "o":
        marker = [g._replace(char="◦") for g in marker]
    if row.weak:
        row.weak_split = (marker, rest)
        return
    row.marker, row.segments = marker, rest
    row.update()


def _use_weak_markers(rows: List[Row]) -> None:
    """'1. text' with a normal space is a list item when its second line hangs."""
    for row, below in zip(rows, rows[1:] + [None]):
        if not row.weak:
            continue
        marker, rest = row.weak_split
        text_x = rest[0][0].x0
        if (below is not None and not below.weak and not below.marker
                and abs(below.x0 - text_x) < 0.15 * row.size
                and below.base - row.base < 1.8 * row.size):
            row.marker, row.segments, row.weak = marker, rest, False
            row.update()


def build_paragraphs(rows: List[Row], column: Box, book: FontBook,
                     words: Optional[Set[str]] = None, pictures: Sequence[Box] = ()) -> List[Paragraph]:
    if not rows:
        return []
    _use_weak_markers(rows)
    result = []
    starts = Counter(round(r.left) for r in rows)
    for chain, left, right in _chains(rows, column, pictures):
        for group, align in _split_chain(chain, left, right, book):
            if align == "center" and len(group) == 1:
                place = round(group[0].left)
                if starts[place] + starts[place - 1] + starts[place + 1] >= 3:
                    align = "left"
            if align == "left" and len(group) == 1 and _under_picture(group[0], pictures):
                align = "center"
            result.append(_make(group, align, left, right, book, words))
    return result


# --- which rows belong together (M1) ---

def _look(glyph: Glyph, book: FontBook) -> Tuple[str, bool]:
    face = book_face(book, glyph)
    return face.family, face.bold


def book_face(book: FontBook, glyph: Glyph) -> Face:
    face = book.face(glyph.style.font)
    return face._replace(bold=True) if glyph.style.bold else face


def _chains(rows: List[Row], column: Box, pictures: Sequence[Box]
            ) -> List[Tuple[List[Row], float, float]]:
    """Rows with the same size and an even, close distance, with the space they have."""
    chains: List[Tuple[List[Row], float, float]] = []
    for row in rows:
        left, right = _room(row, column, pictures)
        if chains:
            chain, last_left, last_right = chains[-1]
            last = chain[-1]
            pitch = row.base - last.base
            size = max(row.size, last.size)
            close = 0.7 * size < pitch < 2.1 * size
            even = len(chain) < 2 or abs(pitch - (last.base - chain[-2].base)) < 0.12 * size + 0.3 \
                or abs(pitch - (last.base - chain[-2].base)) < 0.22 * size and last.x1 > right - 0.5 * size
            if (close and even and row.marker is None and not row.weak
                    and abs(row.size - last.size) < 0.12 * size
                    and len(row.segments) == 1 and len(last.segments) == 1
                    and not _LEADER.search(last.text)
                    and abs(left - last_left) < size and abs(right - last_right) < size):
                chain.append(row)
                continue
        chains.append(([row], left, right))
    return chains


def _room(row: Row, column: Box, pictures: Sequence[Box]) -> Tuple[float, float]:
    """The column is narrower beside a picture."""
    left, right = column[0], column[2]
    top, bottom = row.base - 0.7 * row.size, row.base
    for box in pictures:
        if box[1] < bottom and box[3] > top:
            if box[0] >= row.x1 - 1 and box[0] < right:
                right = max(row.x1, box[0] - 0.4 * row.size)
            elif box[2] <= row.left + 1 and box[2] > left and box[0] < left + 0.5 * (column[2] - left):
                left = min(row.left, box[2] + 0.4 * row.size)
    return left, right


def _under_picture(row: Row, pictures: Sequence[Box]) -> bool:
    """A caption stands centred below or above its picture."""
    if row.marker or len(row.segments) > 1:
        return False
    middle = (row.x0 + row.x1) / 2
    for box in pictures:
        near = -0.3 * row.size < row.base - 0.8 * row.size - box[3] < 2.5 * row.size \
            or 0 < box[1] - row.base < 1.5 * row.size
        if near and abs((box[0] + box[2]) / 2 - middle) < 2.5 and abs(box[0] - row.x0) > row.size:
            return True
    return False


def _first_word(row: Row) -> float:
    width = 0.0
    for glyph in row.glyphs:
        if glyph.char == " " or glyph.char in _HYPHENS:
            break
        width = glyph.x1 - row.x0
    return width


def _space(row: Row) -> float:
    return 0.25 * row.size


def _split_chain(chain: List[Row], left: float, right: float, book: FontBook
                 ) -> List[Tuple[List[Row], str]]:
    """Cut where the text would have gone on in the line above if it were one paragraph."""
    if len(chain) == 1:
        return [(chain, _single_align(chain[0], left, right))]
    size = chain[0].size
    tolerance = max(1.0, 0.12 * size)

    centred = _centred(chain, left, right, tolerance)
    if centred:
        return [(chain, "center")]
    own = max(r.x1 for r in chain)
    wraps = all(a.x1 + _space(a) + _first_word(b) > own - 0.5 for a, b in zip(chain, chain[1:]))
    full = sum(1 for r in chain[:-1] if own - r.x1 < tolerance)
    if len(chain) >= 3 and (wraps or full >= max(2, 0.6 * (len(chain) - 1))):
        limit = own
    elif own < right - 0.4 * (right - left):
        limit = own if wraps and _goes_on(chain) and own - left > 0.6 * (right - left) else right
    else:
        limit = max(own, right - 1.5 * size if wraps and _goes_on(chain) else right)

    if (len(chain) >= 2 and max(r.x1 for r in chain) - min(r.x1 for r in chain) < tolerance
            and max(r.x0 for r in chain) - min(r.x0 for r in chain) > 2 * tolerance
            and chain[0].marker is None and own > right - tolerance
            and chain[-1].x0 - left > tolerance):
        return [(chain, "right")]

    groups: List[List[Row]] = [[chain[0]]]
    for above, row in zip(chain, chain[1:]):
        group = groups[-1]
        fits = above.x1 + _space(above) + _first_word(row) < limit - 0.5
        if fits and _starts_small(row) and not _ends_sentence(above) and \
                above.x1 - left > 0.6 * (right - left) and \
                above.x1 + _space(above) + _first_word(row) > own - 0.5:
            fits = False
        edge = group[1].x0 if len(group) > 1 else None
        if edge is not None:
            moved = abs(row.x0 - edge) > tolerance
        else:
            # the first line may be moved to the right, or hang to the left
            moved = not -4.5 * size < row.x0 - above.x0 < 4.5 * size
            if group[0].marker and abs(row.x0 - above.x0) > tolerance:
                moved = abs(row.x0 - group[0].left) > tolerance and row.x0 > above.x0
        if fits or moved or _changes_look(above, row):
            groups.append([row])
        else:
            group.append(row)

    if len(groups) > 1 and max(len(g) for g in groups) <= 2 \
            and sum(1 for g in groups if len(g) == 1) >= 0.5 * len(groups) \
            and max(r.x0 for r in chain) - min(r.x0 for r in chain) < tolerance and not chain[0].marker \
            and not any(_changes_look(a, b) for a, b in zip(chain, chain[1:])):
        return [(chain, "left")]  # an address or a listing: one paragraph with line breaks

    result = []
    for group in groups:
        if len(group) == 1:
            result.append((group, _single_align(group[0], left, right, len(groups) > 1)))
            continue
        ends = [r.x1 for r in group[:-1]]
        edge = max(max(ends), group[-1].x1)
        even = all(edge - e < tolerance for e in ends)
        stretched = max(_stretch(r, book) for r in group[:-1]) > 1.12
        mono = book_face(book, group[0].glyphs[0]).family == MONO
        justify = even and stretched and not mono
        result.append((group, "justify" if justify else "left"))
    return result


def _goes_on(chain: List[Row]) -> bool:
    return all(_starts_small(b) and not _ends_sentence(a) for a, b in zip(chain, chain[1:]))


def _starts_small(row: Row) -> bool:
    char = row.glyphs[0].char
    if re.match(r"\S*(@|://|www\.)", row.text):
        return False
    return char.islower() or char in ",;)"


def _ends_sentence(row: Row) -> bool:
    return row.glyphs[-1].char in ".:;!?"


def _changes_look(above: Row, row: Row) -> bool:
    """Bold line followed by a normal one: a heading and its text."""
    a, b = above.glyphs[-1].style, row.glyphs[0].style
    if a.font == b.font and a.color == b.color and a.bold == b.bold:
        return False
    first = {(g.style.font, g.style.color) for g in above.glyphs if g.char != " "}
    second = {(g.style.font, g.style.color) for g in row.glyphs if g.char != " "}
    return not first & second


def _stretch(row: Row, book: FontBook) -> float:
    """Average space relative to a normal one."""
    spaces = [g.x1 - g.x0 for g in row.glyphs if g.char == " "]
    if not spaces:
        return 1.0
    normal = advance(" ", *book_face(book, row.glyphs[0])) or 0.278
    return sum(spaces) / len(spaces) / (normal * row.size)


def _centred(chain: List[Row], left: float, right: float, tolerance: float) -> bool:
    if chain[0].marker:
        return False
    middles = [(r.x0 + r.x1) / 2 for r in chain]
    if max(middles) - min(middles) > 1.5 * tolerance:
        return False
    if max(r.x0 for r in chain) - min(r.x0 for r in chain) < 2 * tolerance:
        # equal lines: centred only when they stand in the middle of the column
        return min(r.x0 for r in chain) - left > 3 * tolerance and \
            abs(middles[0] - (left + right) / 2) < 1.5 * tolerance
    return True


def _single_align(row: Row, left: float, right: float, in_chain: bool = False) -> str:
    if row.marker or len(row.segments) > 1 or in_chain:
        return "left"
    before, after = row.x0 - left, right - row.x1
    width = right - left
    if before > 0.06 * width and abs(before - after) < max(2.0, 0.03 * width):
        return "center"
    if before > 0.35 * width and after < 1.5:
        return "right"
    return "left"


# --- the paragraph itself ---

def _make(group: List[Row], align: str, left: float, right: float, book: FontBook,
          words: Optional[Set[str]]) -> Paragraph:
    lines = []
    for number, row in enumerate(group):
        full = number < len(group) - 1 or row.x1 > max(r.x1 for r in group[:-1]) - 0.1 * row.size \
            if align == "justify" else False
        lines.append(make_line(row, book, full))
    _join_ends(group, lines, words)

    size = group[0].size
    x0 = min(r.x0 for r in group[1:]) if len(group) > 1 else group[0].x0
    first_indent = group[0].x0 - x0
    if abs(first_indent) < 0.1 * size:
        first_indent = 0.0
    if group[0].marker:
        x0, first_indent = group[0].x0, 0.0
    ends = max(r.x1 for r in group)

    if align == "center":
        middle = sum((r.x0 + r.x1) / 2 for r in group) / len(group)
        half = max(ends - middle, middle - min(r.x0 for r in group))
        half = max(half, min(middle - left, right - middle))
        x0, x1, first_indent = middle - half, middle + half, 0.0
    elif align == "right":
        x0, x1, first_indent = min(left, x0), ends, 0.0
    else:
        x1 = ends if align == "justify" else max(ends, right)

    if align != "justify" or len(group) > 1:
        x1 = _wrap_edge(lines, x0, x1, first_indent, align, max(ends, right))
    if align == "center":
        x0 = 2 * middle - x1

    if len(group) > 1:
        height = (group[-1].base - group[0].base) / (len(group) - 1)
    else:
        height = 1.15 * size
    box = (x0, lines[0].box[1], x1, lines[-1].box[3])
    paragraph = Paragraph(lines, box, align, round(height, 2), round(first_indent, 2))
    if group[0].marker:
        paragraph.marker = make_runs(group[0].marker, group[0].base, group[0].size, book, False)
        paragraph.marker_x = group[0].marker[0].x0
    return paragraph


def _wrap_edge(lines: List[Line], x0: float, x1: float, indent: float, align: str,
               limit: float) -> float:
    """Right edge at which the lines break by themselves; the others get a hard break (M2)."""
    if len(lines) == 1:
        return x1
    widths = [_line_width(line.runs, True) for line in lines]
    start = [indent] + [0.0] * (len(lines) - 1)
    need = max(w + s for w, s in zip(widths, start))
    room = []
    for i in range(len(lines) - 1):
        run = lines[i].runs[-1]
        gap = 0.0 if lines[i].text[-1:] != " " else _run_width(run, " ")
        room.append(widths[i] + start[i] + gap + _word_width(lines[i + 1]))
    width = x1 - x0
    if align == "justify":
        # the edge is given; the last soft line may only be a little too wide
        for i, value in enumerate(room):
            if value <= width:
                lines[i].hard_break = True
        return x1
    good = [r for r in room if r > need + 0.2]
    free = min(good) if good else limit - x0
    for i, value in enumerate(room):
        if value <= need + 0.2:
            lines[i].hard_break = True
    edge = need + min(max(0.6 * (free - need), 0.1), 6.0)
    if len(good) < len(room):
        edge = min(edge, need + 0.5 * (free - need))
    if align == "center":
        return x1 if x1 - x0 < free and x1 - x0 >= need else (x0 + x1) / 2 + edge / 2
    return x0 + edge


def _run_width(run: Run, text: str) -> float:
    return text_width(text, run.font, run.size, run.bold, run.italic, run.spacing, run.scale)


def _line_width(runs: List[Run], trimmed: bool) -> float:
    total = 0.0
    for number, run in enumerate(runs):
        text = run.text
        if trimmed and number == len(runs) - 1:
            text = text.rstrip(" ")
        total += _run_width(run, text)
    return total


def _word_width(line: Line) -> float:
    total = 0.0
    for run in line.runs:
        for end, char in enumerate(run.text):
            if char == " ":
                return total + _run_width(run, run.text[:end])
            if char in _HYPHENS and (end or total):
                return total + _run_width(run, run.text[:end + 1])
        total += _run_width(run, run.text)
    return total


def _join_ends(group: List[Row], lines: List[Line], words: Optional[Set[str]]) -> None:
    """A space between the lines, or none after a divided word."""
    if lines[-1].text.endswith("\u00ad"):
        lines[-1].runs[-1].text = lines[-1].runs[-1].text[:-1] + "-"
    for row, line, below in zip(group, lines, lines[1:]):
        run = line.runs[-1]
        text = line.text
        if len(text) > 1 and text[-1] in _HYPHENS and text[-2].isalpha() and below.text[:1].islower():
            head = re.findall(r"\w+$", text[:-1])
            tail = re.match(r"\w+", below.text)
            whole = (head[0] + tail[0]).lower() if head and tail else ""
            divided = text[-1] == "\u00ad" or words is not None and whole in words
            run.text = run.text[:-1] + ("\u00ad" if divided else "-")
        elif text[-1] in _HYPHENS and len(text) > 1 and text[-2] != " ":
            run.text = run.text.replace("\u00ad", "-")
        elif _is_cjk(text[-1]) and _is_cjk(below.text[:1]):
            pass
        else:
            run.text += " "


def _is_cjk(char: str) -> bool:
    return bool(char) and 0x2E80 <= ord(char) <= 0xFFEF


def make_line(row: Row, book: FontBook, stretched: bool = False) -> Line:
    runs: List[Run] = []
    for number, segment in enumerate(row.segments):
        part = make_runs(trim(segment), row.base, row.size, book, stretched)
        if number:
            part[0].text = "\t" + part[0].text
        runs.extend(part)
    top = max(ASCENT[r.font] * r.size for r in runs)
    low = max(DESCENT[r.font] * r.size for r in runs)
    return Line(runs, (row.x0, row.base - top, row.x1, row.base + low), row.base)


def make_runs(glyphs: List[Glyph], base: float, size: float, book: FontBook,
              stretched: bool) -> List[Run]:
    parts: List[Tuple[tuple, List[Glyph]]] = []
    for glyph in glyphs:
        style = glyph.style
        rise = base - glyph.y
        raised = abs(rise) > 0.1 * size
        if glyph.char == " " and parts:
            # a space never starts a new run unless its line or link differs
            before = parts[-1][0]
            key = before[:-3] + (style.underline, style.strike, style.link) if before[2] == round(
                style.size, 2) else before
        else:
            face = book_face(book, glyph)
            key = (face, round(rise, 1) if raised else 0.0, round(style.size, 2), style.color,
                   style.opacity, style.highlight, style.underline, style.strike, style.link)
        if parts and parts[-1][0] == key:
            parts[-1][1].append(glyph)
        else:
            parts.append((key, [glyph]))

    runs = []
    for number, (key, items) in enumerate(parts):
        face, rise, real, color, opacity, highlight, underline, strike, link = key
        text = "".join(g.char for g in items)
        end = parts[number + 1][1][0].x0 if number + 1 < len(parts) else items[-1].x1
        fit = _fit(items, text, face, real, end - items[0].x0, stretched)
        runs.append(Run(
            text, face.family, fit.size, face.bold, face.italic, underline, strike, color, opacity,
            superscript=rise > 0, subscript=rise < 0, spacing=fit.spacing, scale=fit.scale,
            spacing_only=fit.spacing_only, link=link, highlight=highlight,
            x=round(items[0].x0, 2), rise=rise))
    return runs


def _fit(items: List[Glyph], text: str, face: Face, size: float, target: float,
         stretched: bool) -> Fit:
    gaps = sorted(b.x0 - a.x1 for a, b in zip(items, items[1:]) if a.char != " " and b.char != " ")
    tracking = gaps[len(gaps) // 2] if len(gaps) >= 3 else 0.0
    if abs(tracking) < 0.02 * size:
        tracking = 0.0
    spaces = [g for g in items if g.char == " "]
    solid = text.replace(" ", "")
    if not solid:
        return Fit(round_size(size), 0.0, 1.0, 0.0)
    if spaces and (stretched or _wide(spaces, size)):
        # only the words count, the program stretches the spaces again
        target -= sum(g.x1 - g.x0 for g in spaces)
        text = solid
    # characters the standard font does not have keep the width they had
    missing = [g for g in items if g.char != " " and advance(g.char, *face) is None]
    if missing:
        target -= sum(g.x1 - g.x0 for g in missing)
        text = "".join(c for c in text if advance(c, *face) is not None)
        if not text:
            return Fit(round_size(size), 0.0, 1.0, 0.0)
    return fit_width(text, face, size, target, tracking)


def _wide(spaces: List[Glyph], size: float) -> bool:
    return sum(g.x1 - g.x0 for g in spaces) / len(spaces) > 0.55 * size


def simple_paragraph(piece: Piece, book: FontBook) -> Paragraph:
    """One piece on its own, for text outside of the flow."""
    row = Row([piece.glyphs])
    line = make_line(row, book)
    return Paragraph([line], (row.x0, line.box[1], row.x1, line.box[3]),
                     line_height=round(1.15 * row.size, 2))
