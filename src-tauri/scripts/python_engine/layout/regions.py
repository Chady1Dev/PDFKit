"""Bands, columns and reading order (S1), header and footer (S2)."""

import re
from collections import Counter
from dataclasses import dataclass, field
from typing import Dict, List, Optional, Sequence, Tuple

from .model import Box
from .text import Piece


@dataclass
class Item:
    """A line fragment or a table on the way to its column."""
    box: Box
    size: float
    piece: Optional[Piece] = None
    grid: object = None

    @property
    def middle(self) -> float:
        return (self.box[1] + self.box[3]) / 2

    @property
    def centre(self) -> float:
        return (self.box[0] + self.box[2]) / 2


@dataclass
class Strip:
    """A band before the paragraphs are built."""
    columns: List[Tuple[Box, List[Item]]] = field(default_factory=list)


def split_page(items: List[Item], left: float, right: float, dividers: Sequence[Box],
               panels: Sequence[Box] = ()) -> List[Strip]:
    """Horizontal strips from top to bottom, each with its columns from left to right."""
    if not items:
        return []
    cut = _best_cut(items, dividers, right - left)
    if cut is None:
        top = min(i.box[1] for i in items)
        bottom = max(i.box[3] for i in items)
        return [Strip([((left, top, right, bottom), items)])]
    x, y0, y1 = cut
    above = [i for i in items if i.middle < y0]
    below = [i for i in items if i.middle > y1]
    between = [i for i in items if y0 <= i.middle <= y1]
    columns = _split_columns(between, x, left, right, dividers, panels)
    top = min(i.box[1] for i in between)
    bottom = max(i.box[3] for i in between)
    strip = Strip([((a, top, b, bottom), members) for a, b, members in columns])
    return (split_page(above, left, right, dividers, panels) + [strip]
            + split_page(below, left, right, dividers, panels))


def _split_columns(items: List[Item], x: float, left: float, right: float, dividers: Sequence[Box],
                   panels: Sequence[Box]) -> List[Tuple[float, float, List[Item]]]:
    first = [i for i in items if i.centre < x]
    second = [i for i in items if i.centre >= x]
    result = []
    edge = max(i.box[2] for i in first)
    start = min(i.box[0] for i in second)
    for members, a, b in ((first, left, edge), (second, start, right)):
        a = min(a, min(i.box[0] for i in members))
        b = max(b, max(i.box[2] for i in members))
        cut = _best_cut(members, dividers, b - a)
        # a further column only when it runs along the whole strip
        if cut and not any(i.middle < cut[1] or i.middle > cut[2] for i in members):
            result += _split_columns(members, cut[0], a, b, dividers, panels)
        else:
            result.append((*_panel_width(members, a, b, panels), members))
    return result


def _panel_width(items: List[Item], a: float, b: float, panels: Sequence[Box]) -> Tuple[float, float]:
    """A column that fills a coloured box may use the width of that box."""
    left, right = min(i.box[0] for i in items), max(i.box[2] for i in items)
    for box in panels:
        if box[0] <= left and right <= box[2] and all(box[1] < i.middle < box[3] for i in items):
            margin = max(0.0, min(left - box[0], box[2] - right))
            return box[0] + margin, box[2] - margin
    return a, b


def _best_cut(items: List[Item], dividers: Sequence[Box], width: float
              ) -> Optional[Tuple[float, float, float]]:
    """x of a gutter and the height it runs through."""
    if len(items) < 2 or len(items) < 4 and not dividers:
        return None
    starts = Counter(round(i.box[0]) for i in items)
    candidates = {x - 1.0 for x in starts if starts[x] + starts[x - 1] + starts[x + 1] >= 3}
    for d in dividers:
        candidates.add((d[0] + d[2]) / 2)
    best, best_score = None, 0.0
    ordered = sorted(items, key=lambda i: i.box[1])
    for x in sorted(candidates):
        near = [d for d in dividers if abs((d[0] + d[2]) / 2 - x) < 14]
        blockers = [(i.box[1], i.box[3]) for i in ordered if i.box[0] < x - 1 and i.box[2] > x + 1]
        free, reach = [], float("-inf")
        for a, b in blockers:
            free.append((reach, a))
            reach = max(reach, b)
        free.append((reach, float("inf")))
        # boxes side by side divide the page only as far as they reach
        free += [(max(a, d[1]), min(b, d[3])) for d in near for a, b in list(free)]
        for a, b in free:
            if b <= a:
                continue
            members = [i for i in ordered if a <= i.middle <= b]
            if not members:
                continue
            top, bottom = members[0].box[1], max(i.box[3] for i in members)
            divided = any(min(d[3], bottom) - max(d[1], top) > 0.8 * (bottom - top) for d in near)
            score = _score(members, x, width, divided)
            if score > best_score:
                best, best_score = (x, a, b), score
    return _tighten(items, best) if best else None


def _tighten(items: List[Item], cut: Tuple[float, float, float]) -> Tuple[float, float, float]:
    """Lines above both columns that stand alone on one side belong to the strip above."""
    x, a, b = cut
    members = sorted((i for i in items if a <= i.middle <= b), key=lambda i: i.box[1])
    start = max(min(i.box[1] for i in members if i.centre < x),
                min(i.box[1] for i in members if i.centre >= x))
    lone = [i for i in members if i.box[3] < start]
    rest = [i for i in members if i.box[3] >= start]
    if lone and len(lone) <= 3:
        low, high = max(i.box[3] for i in lone), min(i.box[1] for i in rest)
        if high - low > 0.7 * lone[-1].size or high > low and lone[-1].size > 1.25 * rest[0].size:
            a = (low + high) / 2
    middles = [i.middle for i in members if i.middle >= a]
    return x, max(a, min(middles) - 0.1), min(b, max(middles) + 0.1)


def _score(members: List[Item], x: float, width: float, divided: bool) -> float:
    first = [i for i in members if i.centre < x]
    second = [i for i in members if i.centre >= x]
    if min(len(first), len(second)) < (1 if divided else 2):
        return 0.0
    size = sorted(i.size for i in members)[len(members) // 2]
    gutter = min(i.box[0] for i in second) - max(i.box[2] for i in first)
    if gutter < (0.4 if divided else 0.75) * size:
        return 0.0
    sides = []
    for side in (first, second):
        left, right = min(i.box[0] for i in side), max(i.box[2] for i in side)
        if right - left < max(0.12 * width, 4 * size) and not divided:
            return 0.0  # list markers or line numbers
        sides.append((min(i.box[1] for i in side), max(i.box[3] for i in side), right - left))
    shared = min(sides[0][1], sides[1][1]) - max(sides[0][0], sides[1][0])
    if shared < (0.6 if divided else 2.5) * size:
        return 0.0
    if not divided and _is_row_wise(first, second):
        return 0.0
    return shared * (1.5 if divided else 1.0) * min(1.0, gutter / (1.5 * size) + 0.4)


def _is_row_wise(first: List[Item], second: List[Item]) -> bool:
    """Short texts facing each other on the same lines: label and value, not columns."""
    if any(i.grid is not None for i in first + second):
        return False
    lines1 = sorted(i.box[3] for i in first)
    paired = set()
    for item in second:
        for y in lines1:
            if abs(y - item.box[3]) < 0.2 * item.size:
                paired.add(round(y))
    if len(paired) < 0.75 * min(_line_count(first), _line_count(second)):
        return False
    return not (_is_prose_only(first) and _is_prose_only(second))


def _is_prose_only(items: List[Item]) -> bool:
    """Every column among the items is running text."""
    columns: List[List] = []
    for item in sorted(items, key=lambda i: i.box[0]):
        if columns and item.box[0] < columns[-1][1]:
            columns[-1][1] = max(columns[-1][1], item.box[2])
            columns[-1][2].append(item)
        else:
            columns.append([item.box[0], item.box[2], [item]])
    wide = [c for c in columns if any(i.piece and len(i.piece.glyphs) > 2 for i in c[2])]
    return bool(wide) and all(_is_prose(c[2], c[1] - c[0]) for c in wide)


def _is_prose(items: List[Item], width: float) -> bool:
    """Lines that mostly fill their column and go on from one to the next."""
    lines = [i for i in sorted(items, key=lambda i: i.box[3]) if i.piece and len(i.piece.glyphs) > 2]
    if len(lines) < 3:
        return False
    texts = [i.piece.text for i in lines]
    full = sum(1 for i in lines if i.box[2] - i.box[0] > 0.7 * width) / len(lines)
    going = sum(1 for a, b in zip(texts, texts[1:]) if b[0].islower() and a[-1] not in ".:;!?")
    length = sum(len(t) for t in texts) / len(texts)
    return full >= 0.45 and (length > 28 or length > 16 and going >= 0.25 * (len(lines) - 1))


def _line_count(items: List[Item]) -> int:
    return len({round(i.box[3] / 3) for i in items})


# --- header and footer ---

def signature(piece: Piece) -> Tuple[str, int]:
    """The same on every page although the page number changes."""
    text = re.sub(r"\d+", "#", piece.text.strip())
    if re.fullmatch(r"[ivxlc]+", text):
        text = "#"
    return text, round(piece.baseline / 4)


class Repeats:
    """Finds what stands at the same place at the top or bottom of several pages."""

    EDGE = 0.14

    def __init__(self) -> None:
        self.counts: Counter = Counter()
        self.pages = 0

    def add(self, pieces: Sequence[Piece], height: float) -> None:
        self.pages += 1
        self.counts.update({signature(p) for p in pieces if p.baseline < self.EDGE * height
                            or p.baseline > (1 - self.EDGE) * height})

    def _known(self, piece: Piece) -> bool:
        text, y = signature(piece)
        count = max(self.counts[(text, y + d)] for d in (-1, 0, 1))
        return count >= max(2, 0.3 * min(self.pages, 12))

    def split(self, pieces: Sequence[Piece], height: float) -> Tuple[List[Piece], List[Piece], List[Piece]]:
        """Header, footer and the rest. Only an unbroken row of repeated lines from the edge counts."""
        header = self._run([p for p in pieces if p.baseline < self.EDGE * height], False)
        footer = self._run([p for p in pieces if p.baseline > (1 - self.EDGE) * height], True)
        taken = {id(p) for p in header + footer}
        return header, footer, [p for p in pieces if id(p) not in taken]

    def _run(self, pieces: List[Piece], from_bottom: bool) -> List[Piece]:
        lines: Dict[int, List[Piece]] = {}
        for piece in pieces:
            lines.setdefault(round(piece.baseline), []).append(piece)
        result: List[Piece] = []
        for key in sorted(lines, reverse=from_bottom):
            known = [p for p in lines[key] if self._known(p)]
            if not known:
                break
            result += known
            if len(known) < len(lines[key]):
                break
        return result
