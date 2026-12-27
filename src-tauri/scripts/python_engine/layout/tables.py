"""Tables with lines or cell colours (T1), and aligned text without lines (T2)."""

from dataclasses import dataclass, field, replace
from typing import Dict, List, Optional, Sequence, Set, Tuple

from .fonts import FontBook
from .graphics import Drawing, area, cluster, inside, is_white, join, meet, touches
from .model import Box, Cell, Color, Paragraph, Shape, Table
from .paragraphs import Row, build_paragraphs, group_rows, make_row
from .text import Piece, split_piece

SNAP = 2.4  # lines closer than this are one line
Border = Tuple[float, Color]


@dataclass
class Segment:
    level: bool  # horizontal
    at: float  # y of a horizontal, x of a vertical line
    start: float
    end: float
    border: Optional[Border]  # None for the edge of a coloured area
    source: int


@dataclass
class CellArea:
    row: int
    col: int
    row_span: int
    col_span: int
    box: Box
    pieces: List[Piece] = field(default_factory=list)
    fill: Optional[Color] = None
    borders: Tuple[Optional[Border], ...] = (None, None, None, None)


@dataclass
class Grid:
    box: Box
    xs: List[float]
    ys: List[float]
    cells: List[CellArea]
    z: int


def _segments(drawings: Sequence[Drawing], page_area: float) -> List[Segment]:
    result = []
    shades = _line_shades(drawings)
    for number, d in enumerate(drawings):
        x0, y0, x1, y1 = d.box
        if d.opacity < 0.05 or number in shades:
            continue
        if d.horizontal:
            border = None if d.white_only else (d.stroke_width or y1 - y0, d.color)
            result.append(Segment(True, (y0 + y1) / 2, x0, x1, border, number))
        elif d.vertical:
            border = None if d.white_only else (d.stroke_width or x1 - x0, d.color)
            result.append(Segment(False, (x0 + x1) / 2, y0, y1, border, number))
        elif d.kind == "rect" and area(d.box) < 0.9 * page_area and min(x1 - x0, y1 - y0) > 4:
            if d.stroke is not None and not is_white(d.stroke):
                border = (d.stroke_width, d.stroke)
            elif d.fill is not None and not is_white(d.fill):
                border = None
            else:
                continue
            result += [Segment(True, y0, x0, x1, border, number), Segment(True, y1, x0, x1, border, number),
                       Segment(False, x0, y0, y1, border, number), Segment(False, x1, y0, y1, border, number)]
    return result


def _line_shades(drawings: Sequence[Drawing]) -> Set[int]:
    """Shading of single text lines, painted on the same colour of the whole cell right after it."""
    result: Set[int] = set()
    recent: List[Drawing] = []
    for number, d in enumerate(drawings):
        if d.kind != "rect" or d.fill is None or d.stroke is not None or d.horizontal or d.vertical:
            continue
        if any(o.fill == d.fill and inside(d.box, o.box, 0.5) and area(d.box) < 0.98 * area(o.box) for o in recent):
            result.add(number)
        else:
            recent = recent[-11:] + [d]
    return result


def _positions(values: List[Tuple[float, float]], snap: float = SNAP) -> List[float]:
    """Nearby positions as one, weighted by length."""
    result: List[List[Tuple[float, float]]] = []
    for value in sorted(values):
        if result and value[0] - result[-1][-1][0] <= snap and value[0] - result[-1][0][0] <= 2 * snap:
            result[-1].append(value)
        else:
            result.append([value])
    return [sum(v * w for v, w in group) / sum(w for _, w in group) for group in result]


def _nearest(values: List[float], value: float) -> int:
    return min(range(len(values)), key=lambda i: abs(values[i] - value))


def find_ruled(drawings: List[Drawing], pieces: List[Piece], page_area: float
               ) -> Tuple[List[Grid], Set[int], Set[int]]:
    """Tables, the numbers of the drawings they use and the ids of the pieces they hold."""
    segments = _segments(drawings, page_area)
    shades = _line_shades(drawings)
    grids: List[Grid] = []
    used: Set[int] = set()
    taken: Set[int] = set()
    if len(segments) < 4 or len(segments) > 20000:
        return grids, used, taken
    boxes = [(s.start, s.at, s.end, s.at) if s.level else (s.at, s.start, s.at, s.end) for s in segments]
    for group in sorted(cluster(boxes, 1.8), key=len, reverse=True):
        members = [segments[i] for i in group]
        grid = _grid(members, drawings, [p for p in pieces if id(p) not in taken])
        if grid is None or any(area(meet(grid.box, g.box)) > 0.2 * area(grid.box) for g in grids):
            continue
        grids.append(grid)
        numbers = {s.source for s in members}
        for number, d in enumerate(drawings):
            if number in numbers or d.kind in ("rect", "line") and inside(d.box, grid.box, 1.5) \
                    and (number in shades or _belongs(d, grid)):
                used.add(number)
        for piece in pieces:
            if id(piece) not in taken and _in(piece, grid.box):
                taken.add(id(piece))
    return grids, used, taken


def _belongs(d: Drawing, grid: Grid) -> bool:
    """A cell fill or a line on the grid; other marks inside a cell stay shapes."""
    if d.horizontal:
        return any(abs((d.box[1] + d.box[3]) / 2 - y) < SNAP for y in grid.ys)
    if d.vertical:
        return any(abs((d.box[0] + d.box[2]) / 2 - x) < SNAP for x in grid.xs)
    if max(d.box[2] - d.box[0], d.box[3] - d.box[1]) < 3.5:  # corner of a border
        return any(abs(d.box[0] - x) < 4 for x in grid.xs) and any(abs(d.box[1] - y) < 4 for y in grid.ys)
    if d.stroke is not None:
        return False
    return is_white(d.fill) or any(area(meet(d.box, c.box)) > 0.8 * area(c.box) for c in grid.cells)


def _in(piece: Piece, box: Box) -> bool:
    x = (piece.box[0] + piece.box[2]) / 2
    y = piece.baseline - 0.3 * piece.size
    return box[0] < x < box[2] and box[1] < y < box[3]


def _grid(segments: List[Segment], drawings: Sequence[Drawing], pieces: List[Piece]) -> Optional[Grid]:
    level = _without_shades(_without_padding([s for s in segments if s.level]), drawings)
    upright = _without_padding([s for s in segments if not s.level])
    if len(level) < 2:
        return None
    ys = _positions([(s.at, s.end - s.start) for s in level])
    xs = _positions([(s.at, s.end - s.start) for s in upright]) if upright else []
    # open sides: the ends of the lines are the edge of the table
    left, right = _common_end(level, True), _common_end(level, False)
    if left is not None and (not xs or left < xs[0] - 3 * SNAP):
        xs.insert(0, left)
    if right is not None and (not xs or right > xs[-1] + 3 * SNAP):
        xs.append(right)
    top, bottom = _common_end(upright, True), _common_end(upright, False)
    if top is not None and top < ys[0] - 3 * SNAP:
        ys.insert(0, top)
    if bottom is not None and bottom > ys[-1] + 3 * SNAP:
        ys.append(bottom)
    rows, cols = len(ys) - 1, len(xs) - 1
    if rows < 1 or cols < 1 or rows * cols < 2 or rows * cols > 20000:
        return None

    # what runs along every edge of the grid: a border, () for a colour edge, None for nothing
    across = [[None] * cols for _ in range(rows + 1)]
    down = [[None] * (cols + 1) for _ in range(rows)]
    _mark(across, level, ys, xs, False)
    _mark(down, upright, xs, ys, True)

    sides = [_share(across[0], xs), _share(across[rows], xs),
             _share([r[0] for r in down], ys), _share([r[cols] for r in down], ys)]
    if any(0.1 < s < 0.8 for s in sides) or not (min(sides[:2]) >= 0.8 or min(sides[2:]) >= 0.8):
        return None

    cells = _merge(rows, cols, across, down)
    if len(cells) < 2:
        return None
    box = (xs[0], ys[0], xs[-1], ys[-1])
    own = [p for p in pieces if _in(p, box)]
    areas = [CellArea(r, c, rs, cs, (xs[c], ys[r], xs[c + cs], ys[r + rs])) for r, c, rs, cs in cells]
    if not _assign(own, areas):
        return None
    filled = sum(1 for a in areas if a.pieces)
    if filled < 2 or filled < 0.12 * len(areas):
        return None
    if len(areas) == 2 and filled == 2 and _is_two_columns(areas):
        return None
    if filled < 0.5 * len(areas) and any(
            d.kind == "complex" and area(d.box) > 0.05 * area(box) and inside(d.box, box) for d in drawings):
        return None
    rects = _stacked([d for d in drawings if d.kind == "rect" and d.fill is not None and touches(d.box, box)])
    sources = {id(drawings[s.source]) for s in segments}
    own_fills = [d for d, members in rects if members & sources]
    loose = sum(1 for d in own_fills if not _fills_cells(d.box, areas))
    if loose > 0.2 * len(own_fills):
        return None  # bars of a chart or boxes of a diagram
    for a in areas:
        a.fill = _fill(a.box, [d for d, _ in rects])
        a.borders = (_edge([down[r][a.col] for r in range(a.row, a.row + a.row_span)]),
                     _edge([across[a.row][c] for c in range(a.col, a.col + a.col_span)]),
                     _edge([down[r][a.col + a.col_span] for r in range(a.row, a.row + a.row_span)]),
                     _edge([across[a.row + a.row_span][c] for c in range(a.col, a.col + a.col_span)]))
    return Grid(box, xs, ys, areas, min(drawings[s.source].z for s in segments))


def _without_padding(segments: List[Segment]) -> List[Segment]:
    """Fills often end a little inside the cell; next to a real line their edge says nothing."""
    real: Dict[int, List[Segment]] = {}
    for s in segments:
        if s.border is not None:
            for bucket in range(int(s.at // 8) - 1, int(s.at // 8) + 2):
                real.setdefault(bucket, []).append(s)
    return [s for s in segments if s.border is not None or not any(
        abs(s.at - r.at) < 8 and min(s.end, r.end) - max(s.start, r.start) > 1 for r in real.get(int(s.at // 8), ()))]


def _without_shades(segments: List[Segment], drawings: Sequence[Drawing]) -> List[Segment]:
    """In a table with row lines, equal colours above each other are the lines of one cell."""
    if len(_positions([(s.at, s.end - s.start) for s in segments if s.border is not None])) < 3:
        return segments
    edges: Dict[Tuple[int, Optional[Color]], int] = {}
    for s in segments:
        if s.border is None:
            key = (round(s.at / 2), drawings[s.source].fill)
            edges[key] = edges.get(key, 0) | (1 if s.at > drawings[s.source].box[1] + 1 else 2)

    def inner(s: Segment) -> bool:
        both = 0
        for step in (-1, 0, 1):
            both |= edges.get((round(s.at / 2) + step, drawings[s.source].fill), 0)
        return both == 3

    return [s for s in segments if s.border is not None or not inner(s)]


def _stacked(rects: List[Drawing]) -> List[Tuple[Drawing, Set[int]]]:
    """Fills of one colour that continue each other downwards as one, with the ids of their parts."""
    result: List[Tuple[Drawing, Set[int]]] = []
    ends: Dict[Tuple[int, int, Color], int] = {}
    for d in rects:
        key = (round(d.box[0]), round(d.box[2]), d.fill)
        number = ends.get(key)
        if number is not None and d.stroke is None and abs(d.box[1] - result[number][0].box[3]) < 0.7:
            above, members = result[number]
            result[number] = (replace(above, box=join(above.box, d.box)), members | {id(d)})
        else:
            ends[key] = len(result)
            result.append((d, {id(d)}))
    return result


def _is_two_columns(areas: List[CellArea]) -> bool:
    """Two tall boxes full of text beside each other are page columns, not a table."""
    return areas[0].row == areas[1].row and all(len(group_rows(a.pieces)[0]) > 6 for a in areas)


def _common_end(segments: List[Segment], first: bool) -> Optional[float]:
    if len(segments) < 2:
        return None
    ends = [s.start if first else s.end for s in segments]
    edge = min(ends) if first else max(ends)
    return edge if sum(1 for e in ends if abs(e - edge) < SNAP) >= max(2, 0.5 * len(ends)) else None


def _mark(table: list, segments: List[Segment], lines: List[float], steps: List[float],
          turned: bool) -> None:
    covered: Dict[Tuple[int, int], List[Tuple[float, float, Optional[Border], float]]] = {}
    for s in segments:
        line = _nearest(lines, s.at)
        for step in range(len(steps) - 1):
            a, b = max(s.start, steps[step]), min(s.end, steps[step + 1])
            if b > a:
                covered.setdefault((line, step), []).append((a, b, s.border, s.at))
    for (line, step), parts in covered.items():
        length = steps[step + 1] - steps[step]
        total, reach = 0.0, float("-inf")
        for a, b, *_ in sorted(parts, key=lambda p: p[0]):
            total += max(0.0, b - max(a, reach))
            reach = max(reach, b)
        if total < 0.6 * length:
            continue
        real = [p for p in parts if p[2] is not None]
        value = ()
        if sum(p[1] - p[0] for p in real) >= 0.5 * length:
            value = _joined_width(real, 0.5 * length)
        if turned:
            table[step][line] = value
        else:
            table[line][step] = value


def _joined_width(parts: List[Tuple[float, float, Border, float]], enough: float) -> Border:
    """Two cells may draw their own thin line side by side; together they are one thicker line."""
    main = max(parts, key=lambda p: (p[1] - p[0]) * p[2][0])
    low, high = main[3] - main[2][0] / 2, main[3] + main[2][0] / 2
    for a, b, (width, color), at in sorted(parts, key=lambda p: abs(p[3] - main[3])):
        if b - a >= enough and at - width / 2 <= high + 0.15 and at + width / 2 >= low - 0.15:
            low, high = min(low, at - width / 2), max(high, at + width / 2)
    return round(high - low, 2), main[2][1]


def _share(edges: list, steps: List[float]) -> float:
    total = steps[-1] - steps[0]
    return sum(steps[i + 1] - steps[i] for i, e in enumerate(edges) if e is not None) / max(total, 0.1)


def _edge(values: list) -> Optional[Border]:
    real = [v for v in values if v]
    return max(set(real), key=real.count) if real and len(real) * 2 >= len(values) else None


def _merge(rows: int, cols: int, across: list, down: list) -> List[Tuple[int, int, int, int]]:
    """Cells without a line between them are one; every merged area becomes a rectangle."""
    owner = [[(r, c, r, c) for c in range(cols)] for r in range(rows)]

    def unite(a: Tuple[int, int, int, int], b: Tuple[int, int, int, int]) -> None:
        whole = min(a[0], b[0]), min(a[1], b[1]), max(a[2], b[2]), max(a[3], b[3])
        while True:
            grown = whole
            for r in range(whole[0], whole[2] + 1):
                for c in range(whole[1], whole[3] + 1):
                    o = owner[r][c]
                    grown = min(grown[0], o[0]), min(grown[1], o[1]), max(grown[2], o[2]), max(grown[3], o[3])
            if grown == whole:
                break
            whole = grown
        for r in range(whole[0], whole[2] + 1):
            for c in range(whole[1], whole[3] + 1):
                owner[r][c] = whole

    for r in range(rows):
        for c in range(cols):
            if c + 1 < cols and down[r][c + 1] is None and owner[r][c] != owner[r][c + 1]:
                unite(owner[r][c], owner[r][c + 1])
            if r + 1 < rows and across[r + 1][c] is None and owner[r][c] != owner[r + 1][c]:
                unite(owner[r][c], owner[r + 1][c])
    return [(a, b, c - a + 1, d - b + 1) for a, b, c, d in sorted({o for line in owner for o in line})]


def _assign(pieces: List[Piece], areas: List[CellArea]) -> bool:
    """Give every piece to its cell, cutting pieces that run over a cell edge."""
    cut = letters = 0
    for piece in pieces:
        y = piece.baseline - 0.3 * piece.size
        row = sorted((a for a in areas if a.box[1] <= y < a.box[3]), key=lambda a: a.box[0])
        if not row:
            return False
        edges = [a.box[0] for a in row[1:]]
        for edge in edges:
            for g in piece.glyphs:
                part = 0.25 * (g.x1 - g.x0)
                if g.char != " " and g.x0 + part < edge < g.x1 - part:
                    cut += 1
        letters += len(piece.glyphs)
        for part in split_piece(piece, edges):
            x = (part.box[0] + part.box[2]) / 2
            target = next((a for a in row if a.box[0] <= x < a.box[2]), row[-1] if x > row[-1].box[0] else row[0])
            target.pieces.append(part)
    return cut <= max(1, 0.01 * letters)


def _fills_cells(box: Box, areas: List[CellArea]) -> bool:
    """A cell colour covers whole cells, apart from a small margin."""
    for a in areas:
        shared = meet(box, a.box)
        if min(shared[2] - shared[0], shared[3] - shared[1]) > 4:
            missing = max(shared[0] - a.box[0], shared[1] - a.box[1],
                          a.box[2] - shared[2], a.box[3] - shared[3])
            if missing > 8 and area(shared) < 0.8 * area(a.box):
                return False
    return True


def _fill(box: Box, rects: List[Drawing]) -> Optional[Color]:
    color = None
    for d in rects:  # in paint order
        if area(meet(d.box, box)) > 0.75 * area(box):
            base = color or (255, 255, 255)
            color = tuple(round(f * d.opacity + b * (1 - d.opacity)) for f, b in zip(d.fill, base))
    if color is None:
        shares: Dict[Color, float] = {}
        for d in rects:
            if d.opacity > 0.98:
                shares[d.fill] = shares.get(d.fill, 0.0) + area(meet(d.box, box))
        color = next((c for c, share in shares.items() if share > 0.75 * area(box)), None)
    return None if color is None or min(color) >= 254 else color


def build_table(grid: Grid, book: FontBook, words: Optional[Set[str]]) -> Tuple[Table, List[Piece]]:
    """The model table; pieces printed over other text come back separately."""
    over: List[Piece] = []
    rows: Dict[int, List[Row]] = {}
    before: Dict[int, float] = {}
    after: Dict[int, float] = {}
    for number, a in enumerate(grid.cells):
        if not a.pieces:
            continue
        lines, extra = group_rows(a.pieces)
        over += extra
        right = max(p.box[2] for p in a.pieces)
        rows[number] = [make_row(line, right) for line in lines]
        for col, store, value in ((a.col, before, min(r.left for r in rows[number]) - a.box[0]),
                                  (a.col + a.col_span, after, a.box[2] - right)):
            store[col] = min(store.get(col, 1e9), max(0.0, value))
    habits = _column_habits(grid, rows)
    cells = []
    for number, a in enumerate(grid.cells):
        paragraphs: List[Paragraph] = []
        valign = "top"
        if number in rows:
            left = a.box[0] + min(before[a.col], 6.0)
            right = a.box[2] - min(after[a.col + a.col_span], 6.0)
            left = min(left, min(r.left for r in rows[number]))
            right = max(right, max(r.x1 for r in rows[number]))
            paragraphs = build_paragraphs(rows[number], (left, a.box[1], right, a.box[3]), book, words)
            for p in paragraphs:
                _align(p, left, right, habits.get((a.col, a.col_span)))
            above = paragraphs[0].lines[0].box[1] - a.box[1]
            below = a.box[3] - paragraphs[-1].lines[-1].box[3]
            size = paragraphs[0].lines[0].runs[0].size
            if abs(above - below) < max(2.5, 0.3 * size):
                valign = "middle"
            elif below < above:
                valign = "bottom"
        cells.append(Cell(a.row, a.col, a.row_span, a.col_span, paragraphs, a.fill, valign, a.borders))
    widths = [b - a for a, b in zip(grid.xs, grid.xs[1:])]
    heights = [b - a for a, b in zip(grid.ys, grid.ys[1:])]
    return Table(grid.box, widths, heights, cells, grid.z), over


def _column_habits(grid: Grid, rows: Dict[int, List[Row]]) -> Dict[Tuple[int, int], str]:
    """Alignment that all single lines of a column share."""
    edges: Dict[Tuple[int, int], List[Tuple[float, float]]] = {}
    for number, lines in rows.items():
        a = grid.cells[number]
        edges.setdefault((a.col, a.col_span), []).extend((r.left, r.x1) for r in lines)
    result = {}
    for key, values in edges.items():
        if len(values) < 2 or max(b - a for a, b in values) - min(b - a for a, b in values) < 2:
            continue
        for name, position in (("left", lambda v: v[0]), ("right", lambda v: v[1]),
                               ("center", lambda v: (v[0] + v[1]) / 2)):
            places = sorted(position(v) for v in values)
            middle = places[len(places) // 2]
            if sum(1 for x in places if abs(x - middle) < 1.0) >= 0.8 * len(places):
                result[key] = name
                break
    return result


def _align(p: Paragraph, left: float, right: float, habit: Optional[str]) -> None:
    """In a cell the position of a single line between the borders tells the alignment."""
    if len(p.lines) > 1 or p.marker or any("\t" in r.text for r in p.lines[0].runs):
        return
    line = p.lines[0]
    before, after = line.box[0] - left, right - line.box[2]
    size = line.runs[0].size
    centred = before > 0.15 * size and abs(before - after) < max(1.5, 0.05 * (right - left))
    flush = before > 0.5 * size and after < max(1.0, 0.25 * size) and before > 2 * after
    if habit == "center" or habit is None and centred:
        p.align = "center"
        half = max(0.0, min(before, after))
        p.box = (line.box[0] - half, p.box[1], line.box[2] + half, p.box[3])
    elif habit == "right" or habit is None and flush:
        p.align = "right"
        p.box = (left, p.box[1], line.box[2], p.box[3])
    else:
        p.align = "left"
        p.box = (line.box[0], p.box[1], right, p.box[3])


# --- tables with row lines or row colours only ---

@dataclass
class Rule:
    """A level line, or the edge of a coloured row, over the full width of a table."""
    y: float
    x0: float
    x1: float
    border: Optional[Border]
    sources: Set[int]


def _rules(segments: List[Segment]) -> List[Rule]:
    """Pieces of one line joined: tables often draw it cell by cell."""
    result: List[Rule] = []
    for s in sorted((s for s in segments if s.level), key=lambda s: (round(s.at), s.start)):
        for r in reversed(result[-40:]):
            if abs(r.y - s.at) < 1.6 and s.start <= r.x1 + 3 and s.end >= r.x0 - 3:
                r.x0, r.x1 = min(r.x0, s.start), max(r.x1, s.end)
                r.border = r.border or s.border
                r.sources.add(s.source)
                break
        else:
            result.append(Rule(s.at, s.start, s.end, s.border, {s.source}))
    return result


def find_lined(drawings: List[Drawing], pieces: List[Piece], page_area: float
               ) -> Tuple[List[Grid], Set[int], Set[int]]:
    """Tables whose rows are divided by lines or colours but whose columns are not."""
    grids: List[Grid] = []
    used: Set[int] = set()
    taken: Set[int] = set()
    segments = _segments(drawings, page_area)
    shades = _line_shades(drawings)
    if len(segments) > 5000:
        return grids, used, taken
    upright = [s for s in segments if not s.level and s.border is not None and s.end - s.start > 6]
    families: List[List[Rule]] = []
    for rule in sorted(_rules(segments), key=lambda r: r.y):
        if rule.x1 - rule.x0 < 80:
            continue
        for family in families:
            if abs(family[0].x0 - rule.x0) < 3 and abs(family[0].x1 - rule.x1) < 3:
                if rule.y - family[-1].y < 2.0:
                    family[-1].border = family[-1].border or rule.border
                    family[-1].sources |= rule.sources
                else:
                    family.append(rule)
                break
        else:
            families.append([rule])
    for family in families:
        if len(family) < 2 or len(set().union(*(r.sources for r in family))) < 2:
            continue  # one coloured box is a background
        x0, x1 = family[0].x0, family[0].x1
        if any(x0 - 2 < s.at < x1 + 2 and s.end > family[0].y + 3 and s.start < family[-1].y - 3
               for s in upright):
            continue
        own = [p for p in pieces if id(p) not in taken and x0 - 2 < (p.box[0] + p.box[2]) / 2 < x1 + 2
               and family[0].y - 40 < p.baseline < family[-1].y]
        if _is_part_of_wider(family, own, pieces, families):
            continue  # rules under some columns only, see find_aligned
        for start, end, rows in _tabular_runs(family, own):
            grid = _lined_grid(family[start:end + 1], rows, drawings, segments)
            if grid is None or not _holds_all(grid, own):
                continue
            grids.append(grid)
            for rule in family[start:end + 1]:
                used |= rule.sources
            for number, d in enumerate(drawings):
                if d.kind in ("rect", "line") and inside(d.box, grid.box, 1.5) \
                        and (number in shades or _belongs(d, grid)):
                    used.add(number)
            taken |= {id(p) for p in own if _in(p, grid.box)}
    return grids, used, taken


def _is_part_of_wider(family: List[Rule], own: List[Piece], pieces: List[Piece],
                      families: List[List[Rule]]) -> bool:
    """Whether the rows go on beside the rules, with short texts that have no rules of their own."""
    x0, x1, top, bottom = family[0].x0, family[0].x1, family[0].y, family[-1].y
    if any(f is not family and (f[0].x0 > x1 - 3 or f[0].x1 < x0 + 3)
           and any(abs(a.y - b.y) < 2 for a in f for b in family) for f in families):
        return False
    lines = {round(p.baseline) for p in own if p.baseline > top}
    beside = {round(p.baseline) for p in pieces if top < p.baseline < bottom and len(p.glyphs) < 40
              and not x0 - 2 < (p.box[0] + p.box[2]) / 2 < x1 + 2}
    both = sum(1 for y in lines if beside & {y - 1, y, y + 1})
    return bool(lines) and both >= 0.7 * len(lines)


def _holds_all(grid: Grid, pieces: List[Piece]) -> bool:
    """Whether every text inside the box of the table is in one of its cells."""
    count = sum(len(p.text.replace(" ", "")) for p in pieces if _in(p, grid.box))
    return count == sum(len(p.text.replace(" ", "")) for c in grid.cells for p in c.pieces)


def _tabular_runs(family: List[Rule], pieces: List[Piece]) -> List[Tuple[int, int, List[List[Row]]]]:
    """First and last line of every stretch with table rows, and the text rows between the lines.

    The first list of rows is the header above the first line, it may be empty.
    """
    grouped, over = group_rows(pieces)
    if over:
        return []
    rows = [make_row(r, tabular=True) for r in grouped]
    between = [[r for r in rows if a.y < r.base - 0.3 * r.size < b.y] for a, b in zip(family, family[1:])]
    good = [bool(rows) and sum(1 for r in rows if len(r.segments) > 1 or r.marker) >= 0.5 * len(rows)
            for rows in between]
    result = []
    i = 0
    while i < len(good):
        if not good[i]:
            i += 1
            continue
        j = i
        while j < len(good) and good[j]:
            j += 1
        top = family[i].y
        header = [r for r in rows if r.base - 0.3 * r.size < top and top - r.base < 1.6 * r.size
                  and len(r.segments) > 1]
        result.append((i, j, [header] + between[i:j]))
        i = j
    return result


def _whole(row: Row) -> List[List]:
    """All parts of a row; in a table a number in front is a cell, not a list marker."""
    return ([row.marker] if row.marker else []) + row.segments


def _lined_grid(rules: List[Rule], groups: List[List[Row]], drawings: Sequence[Drawing],
                segments: List[Segment]) -> Optional[Grid]:
    texts = [r for g in groups for r in g]
    parts = [_whole(r) for r in texts]
    several = [r for r, p in zip(texts, parts) if len(p) > 1]
    gaps = _gaps(several) if several else []
    if not gaps or len(texts) < 2 or len(texts) < 3 and len(gaps) < 2:
        return None
    if len(rules) < 4 and _runs_on(texts, [(a + b) / 2 for a, b in gaps]):
        return None
    if any("...." in r.text for r in texts) or _is_code(texts):
        return None
    size = texts[0].size
    colour_edges = [s.at for s in segments if not s.level]
    edges = []
    for a, b in gaps:
        near = [x for x in colour_edges if a - 1 <= x <= b + 1]
        edges.append(near[0] if near else (a + b) / 2)
    xs = [rules[0].x0] + edges + [rules[0].x1]
    columns = len(xs) - 1

    def column(x: float) -> int:
        return sum(1 for e in edges if e < x)

    # text rows to table rows: a line between them always divides, a wrapped line never does
    single = [sum(1 for r in g if column(_whole(r)[0][0].x0) == 0) for g in groups[1:]]
    one_each = len(rules) >= 4 and sum(1 for n in single if n <= 1) >= 0.7 * len(single)
    lines: List[List[Row]] = []
    ys: List[float] = []
    for number, group in enumerate(groups):
        if not group:
            continue
        ys.append(rules[number - 1].y if number else group[0].base - 1.1 * group[0].size)
        lines.append([group[0]])
        for above, row in zip(group, group[1:]):
            starts = column(_whole(row)[0][0].x0) == 0 or row.base - above.base > 1.5 * size
            if starts and not (one_each and number):
                ys.append((above.base + 0.25 * above.size + row.base - 0.9 * row.size) / 2)
                lines.append([row])
            else:
                lines[-1].append(row)
    ys.append(rules[-1].y)
    if len(lines) < 2 or len(lines) < 3 and columns < 3:
        return None
    if any(b - a < 2 for a, b in zip(ys, ys[1:])):
        return None

    rects = [d for d in drawings if d.kind == "rect" and d.fill is not None]
    borders = {}
    for rule in rules:
        borders[min(range(len(ys)), key=lambda n: abs(ys[n] - rule.y))] = rule.border
    cells: List[CellArea] = []
    filled = 0
    for r, texts_ in enumerate(lines):
        spans = [(c, c) for c in range(columns)]
        content: Dict[int, List[Piece]] = {}
        for row in texts_:
            for part in _whole(row):
                first, last = column(part[0].x0 + 0.5), column(part[-1].x1 - 0.5)
                content.setdefault(first, []).append(Piece(list(part), row.z))
                if last > first:
                    spans = [(first, last) if first <= a and b <= last else (a, b) for a, b in spans]
        for first, last in sorted(set(spans)):
            if any(a < first <= b or a <= last < b for a, b in set(spans)):
                return None
            box = (xs[first], ys[r], xs[last + 1], ys[r + 1])
            cell = CellArea(r, first, 1, last - first + 1, box, content.get(first, []), _fill(box, rects),
                            (None, borders.get(r), None, borders.get(r + 1)))
            filled += bool(cell.pieces)
            cells.append(cell)
    if filled < 0.5 * len(cells):
        return None
    z = min([drawings[n].z for rule in rules for n in rule.sources] + [r.z for r in texts])
    return Grid((xs[0], ys[0], xs[-1], ys[-1]), xs, ys, cells, z)


# --- tables without lines (T2) ---

def find_aligned(rows: List[Row], panels: Sequence[Box] = ()) -> List[Tuple[int, int, List[float]]]:
    """Runs of rows that form a table: first row, last row + 1 and the column edges."""
    result = []
    i = 0
    while i < len(rows):
        if len(rows[i].segments) < 2 or rows[i].marker:
            i += 1
            continue
        j = i + 1
        while j < len(rows) and rows[j].base - rows[j - 1].base < 3.2 * rows[j].size \
                and rows[j].marker is None and (len(rows[j].segments) > 1 or _fits_in(rows[i:j], rows[j])):
            j += 1
        while len(rows[j - 1].segments) < 2:
            j -= 1
        found = _aligned_run(rows[i:j], panels)
        if found:
            result.append((i, j, found))
            i = j
        else:
            i += 1
    return result


def _fits_in(above: List[Row], row: Row) -> bool:
    """A row with one text that stays inside one column of the rows above."""
    edges = _gaps(above)
    return bool(edges) and not any(row.x0 < a and row.x1 > b for a, b in edges)


def _gaps(rows: List[Row]) -> List[Tuple[float, float]]:
    """Vertical strips that no text of the rows touches."""
    spans = sorted((s[0].x0, s[-1].x1) for r in rows for s in r.segments)
    gaps, reach = [], spans[0][1]
    for a, b in spans[1:]:
        if a - reach > 0.6 * rows[0].size:
            gaps.append((reach, a))
        reach = max(reach, b)
    return gaps


def _aligned_run(rows: List[Row], panels: Sequence[Box]) -> Optional[List[float]]:
    if len(rows) < 3 or any("...." in r.text or ". . ." in r.text for r in rows) or _is_code(rows):
        return None
    gaps = _gaps(rows)
    if not gaps:
        return None
    columns = len(gaps) + 1
    edges = [(a + b) / 2 for a, b in gaps]
    cells: List[List[Optional[Tuple[float, float, int, float]]]] = [[None] * columns for _ in rows]
    for number, row in enumerate(rows):
        for s in row.segments:
            middle = (s[0].x0 + s[-1].x1) / 2
            col = sum(1 for e in edges if e < middle)
            if cells[number][col] is not None:
                return None  # a tab inside a column: not regular enough
            cells[number][col] = (s[0].x0, s[-1].x1, len(s), _digits_end(s))
    full = sum(1 for line in cells for c in line if c) / (columns * len(rows))
    aligned = 0
    size = rows[0].size
    for col in range(columns):
        found = [line[col] for line in cells if line[col]]
        if len(found) < 2:
            return None
        for key in (lambda c: c[0], lambda c: c[1], lambda c: (c[0] + c[1]) / 2, lambda c: c[3]):
            values = sorted(key(c) for c in found)
            middle = values[len(values) // 2]
            if sum(1 for v in values if abs(v - middle) < 0.25 * size + 0.5) >= 0.75 * len(values):
                aligned += 1
                break
        else:
            if col == 0 and columns > 2 and _is_indented([c[0] for c in found], size):
                aligned += 1
    if aligned < columns or full < 0.6:
        return None
    if columns == 2:
        letters = sum(c[2] for line in cells for c in line if c)
        if len(rows) < 4 or full < 0.85 or letters > 45 * len(rows):
            return None
    if _runs_on(rows, edges) or _in_panels(rows, panels):
        return None
    return edges


def _is_indented(lefts: List[float], size: float) -> bool:
    """The names of items and subtotals start at two or three steps."""
    steps = _positions([(x, 1.0) for x in lefts], 0.25 * size)
    return len(steps) <= 3 and steps[-1] - steps[0] < 5 * size \
        and all(sum(1 for x in lefts if abs(x - s) < 0.25 * size + 0.5) >= 2 for s in steps)


def _digits_end(segment: List) -> float:
    """The right edge without what hangs over a column of numbers: (1.250), 12%, 7*."""
    return next((g.x1 for g in reversed(segment) if g.char.isalnum()), segment[-1].x1)


def _is_code(rows: List[Row]) -> bool:
    """Every letter equally wide: a listing, where spaces make the columns."""
    widths = {round((g.x1 - g.x0) / g.style.size, 2) for r in rows for g in r.glyphs if g.char.isalnum()}
    return len(widths) == 1 and sum(len(r.glyphs) for r in rows) > 40


def _runs_on(rows: List[Row], edges: List[float]) -> bool:
    """Whether a column is running text that goes on from line to line."""
    columns: Dict[int, List[List]] = {}
    for row in rows:
        for s in row.segments:
            columns.setdefault(sum(1 for e in edges if e < (s[0].x0 + s[-1].x1) / 2), []).append(s)
    for lines in columns.values():
        width = max(s[-1].x1 - s[0].x0 for s in lines)
        going = sum(1 for a, b in zip(lines, lines[1:])
                    if b[0].char.islower() and a[-1].char not in ".:;!?" and len(a) > 9
                    and a[-1].x1 - a[0].x0 > 0.7 * width)
        if len(lines) >= 3 and going >= 0.35 * (len(lines) - 1) and going >= 2:
            return True
    return False


def _in_panels(rows: List[Row], panels: Sequence[Box]) -> bool:
    """Texts that stand in different coloured boxes are not one table."""
    homes = set()
    for row in rows:
        for s in row.segments:
            x, y = (s[0].x0 + s[-1].x1) / 2, row.base - 0.3 * row.size
            for number, box in enumerate(panels):
                if box[0] < x < box[2] and box[1] < y < box[3]:
                    homes.add(number)
    boxes = [panels[n] for n in homes]
    return any(a[2] <= b[0] and min(a[3], b[3]) - max(a[1], b[1]) > 2.5 * rows[0].size
               for a in boxes for b in boxes)


def aligned_grid(rows: List[Row], edges: List[float], column: Box, shapes: Sequence[Shape] = ()
                 ) -> Tuple[Grid, List[Shape]]:
    """The grid of aligned rows. Lines between the rows become borders and are returned as well."""
    size = rows[0].size
    end = max(r.x1 for r in rows)
    xs = [min(r.x0 for r in rows)] + edges + [max(end, min(column[2], end + size))]
    ys = [rows[0].base - 0.95 * size]
    for a, b in zip(rows, rows[1:]):
        ys.append((a.base + 0.25 * a.size + b.base - 0.9 * b.size) / 2)
    ys.append(rows[-1].base + 0.3 * size)

    borders: Dict[Tuple[int, int], Border] = {}
    used: List[Shape] = []
    for shape in sorted((s for s in shapes if s.kind == "line" and s.stroke is not None), key=lambda s: s.box[1]):
        x0, y, x1, y1 = shape.box
        if abs(y - y1) > 0.1 or x0 < xs[0] - 6 or x1 > xs[-1] + 6 or not ys[0] - size < y < ys[-1] + size:
            continue
        row = sum(1 for r in rows if r.base - 0.3 * r.size < y)
        under = [c for c in range(len(xs) - 1) if min(x1, xs[c + 1]) - max(x0, xs[c]) > 0.5 * (xs[c + 1] - xs[c])]
        if not under or any(r == row for r, _ in borders) and abs(ys[row] - y) > 0.5:
            continue
        ys[row] = y
        borders.update({(row, c): (shape.stroke_width, shape.stroke) for c in under})
        used.append(shape)

    cells = []
    for r, row in enumerate(rows):
        for c in range(len(xs) - 1):
            cell = CellArea(r, c, 1, 1, (xs[c], ys[r], xs[c + 1], ys[r + 1]), borders=(
                None, borders.get((r, c)), None, borders.get((r + 1, c))))
            for s in row.segments:
                if sum(1 for e in edges if e < (s[0].x0 + s[-1].x1) / 2) == c:
                    cell.pieces.append(Piece(s))
            cells.append(cell)
    z = max(row.z for row in rows)
    return Grid((xs[0], ys[0], xs[-1], ys[-1]), xs, ys, cells, z), used
