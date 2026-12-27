"""Drawings that belong to the text: underline, strike, highlight and drawn bullets; hidden text (M6)."""

from typing import List, Sequence, Set, Tuple

from .graphics import Drawing, area, is_white, meet
from .model import Box, Picture
from .text import Glyph, Piece


def apply_lines(pieces: List[Piece], drawings: List[Drawing]) -> Set[int]:
    """Thin lines under or through words become underline and strike. Returns the drawings used."""
    used: Set[int] = set()
    lines = [(n, d) for n, d in enumerate(drawings) if d.horizontal and d.box[2] - d.box[0] > 1.5]
    if not lines:
        return used
    ordered = sorted(pieces, key=lambda p: p.baseline)
    for number, line in lines:
        x0, x1 = line.box[0], line.box[2]
        y = (line.box[1] + line.box[3]) / 2
        hits: List[Tuple[Piece, List[int], str]] = []
        for piece in ordered:
            if piece.baseline < y - 0.3 * piece.size or piece.baseline > y + 0.5 * piece.size:
                continue
            offset = (y - piece.baseline) / piece.size
            kind = "underline" if -0.02 <= offset <= 0.28 else "strike" if -0.45 <= offset <= -0.15 else ""
            if not kind or line.box[3] - line.box[1] > 0.2 * piece.size:
                continue
            found = [i for i, g in enumerate(piece.glyphs)
                     if x0 - 0.3 * piece.size < g.x0 and g.x1 < x1 + 0.3 * piece.size and g.x1 > g.x0]
            while found and piece.glyphs[found[0]].char == " ":
                found.pop(0)
            while found and piece.glyphs[found[-1]].char == " ":
                found.pop()
            if found:
                hits.append((piece, found, kind))
        if not hits:
            continue
        start = min(p.glyphs[f[0]].x0 for p, f, _ in hits)
        end = max(p.glyphs[f[-1]].x1 for p, f, _ in hits)
        size = hits[0][0].size
        # a table border or a rule under a heading is longer than the words above it
        reach = _reach(line, lines)
        if start - reach[0] > 0.45 * size or reach[1] - end > 0.6 * size:
            continue
        for piece, found, kind in hits:
            for i in found:
                g = piece.glyphs[i]
                piece.glyphs[i] = g._replace(style=g.style._replace(**{kind: True}))
        used.add(number)
    return used


def _reach(line: Drawing, lines: List[Tuple[int, Drawing]]) -> Tuple[float, float]:
    """Length of the line with the pieces that continue it, as table borders have them."""
    x0, x1 = line.box[0], line.box[2]
    y = (line.box[1] + line.box[3]) / 2
    level = [d.box for _, d in lines if abs((d.box[1] + d.box[3]) / 2 - y) < 0.8]
    grown = True
    while grown:
        grown = False
        for a, _, b, _ in level:
            if a < x0 - 0.1 and b >= x0 - 1.2 or b > x1 + 0.1 and a <= x1 + 1.2:
                x0, x1 = min(x0, a), max(x1, b)
                grown = True
    return x0, x1


def apply_highlights(pieces: List[Piece], drawings: List[Drawing]) -> Set[int]:
    """A coloured bar exactly behind a few words, not a cell or a box around text."""
    used: Set[int] = set()
    for number, d in enumerate(drawings):
        if d.kind != "rect" or d.fill is None or d.stroke is not None or is_white(d.fill):
            continue
        x0, y0, x1, y1 = d.box
        for piece in pieces:
            if not 0.8 * piece.size <= y1 - y0 <= 1.5 * piece.size or piece.z < d.z:
                continue
            if not (y0 < piece.baseline - 0.55 * piece.size and piece.baseline <= y1 + 0.1):
                continue
            found = [i for i, g in enumerate(piece.glyphs) if g.x0 > x0 - 1.2 and g.x1 < x1 + 1.2]
            if not found:
                continue
            slack = 0.16 * piece.size
            if piece.glyphs[found[0]].x0 - x0 > slack or x1 - piece.glyphs[found[-1]].x1 > 2 * slack:
                continue
            for i in found:
                g = piece.glyphs[i]
                piece.glyphs[i] = g._replace(style=g.style._replace(highlight=d.fill))
            used.add(number)
            break
    return used


def drawn_bullets(pieces: List[Piece], drawings: List[Drawing]) -> Tuple[List[Piece], Set[int]]:
    """Small drawn dots before a line become real bullet characters."""
    bullets: List[Piece] = []
    used: Set[int] = set()
    small = [(n, d) for n, d in enumerate(drawings)
             if d.kind != "line" and 1.0 < d.box[2] - d.box[0] < 9 and 1.0 < d.box[3] - d.box[1] < 9
             and 0.7 < (d.box[2] - d.box[0]) / (d.box[3] - d.box[1]) < 1.45]
    if not small or len(small) > 2000:
        return bullets, used
    for number, d in small:
        x0, y0, x1, y1 = d.box
        middle = (y0 + y1) / 2
        best = None
        for piece in pieces:
            gap = piece.box[0] - x1
            if not 0.1 * piece.size < gap < 3 * piece.size or max(x1 - x0, y1 - y0) > 0.45 * piece.size:
                continue
            if piece.baseline - 0.68 * piece.size < middle < piece.baseline - 0.08 * piece.size:
                if best is None or gap < best.box[0] - x1:
                    best = piece
        if best is None or any(p.box[0] < x0 and p.box[2] > x0 - 0.8 * p.size
                               and p.box[1] < middle < p.box[3] for p in pieces):
            continue
        if d.fill is None:
            char = "□" if d.kind == "rect" else "○"
        else:
            char = "▪" if d.kind == "rect" else "•"
        style = best.glyphs[0].style._replace(color=d.fill or d.color, underline=False, strike=False,
                                              link=None, bold=False, highlight=None)
        bullets.append(Piece([Glyph(char, x0, x1, best.baseline, style)], d.z))
        used.add(number)
    return bullets, used


def visible(pieces: Sequence[Piece], drawings: Sequence[Drawing], pictures: Sequence[Tuple[Box, int]]
            ) -> List[Piece]:
    """Text that is painted over completely was not visible in the PDF either."""
    covers = [(d.box, d.z) for d in drawings if d.kind == "rect" and d.fill is not None and d.opacity > 0.98]
    covers += pictures
    if not covers:
        return list(pieces)
    result = []
    for piece in pieces:
        box = piece.box if not piece.angle else None
        if box is None:
            half = (piece.box[2] - piece.box[0]) / 2.9
            x, y = piece.centre
            box = (x - half, y - half, x + half, y + half)
        core = (box[0], box[1] + 0.2 * piece.size, box[2], box[3] - 0.15 * piece.size)
        if not any(z > piece.z and area(meet(core, cover)) > 0.97 * area(core) for cover, z in covers):
            result.append(piece)
    return result


def opaque(pictures: Sequence[Picture]) -> List[Tuple[Box, int]]:
    """Pictures without transparency: JPEG, or PNG without an alpha channel."""
    return [(p.box, p.z) for p in pictures if p.ext == "jpg" or len(p.data) > 25 and p.data[25] in (0, 2, 3)]
