"""Tables of the page model as PowerPoint tables. PowerPoint makes a row higher when its text does not fit."""

from dataclasses import replace
from typing import Dict, List, Optional, Tuple

from python_engine.layout.model import Cell, Line, Paragraph, Run, Table

from .text import (Placed, add_empty_paragraph, add_fill, add_paragraph, compose, emu, first_baseline,
                   is_fixed, left_edge, natural_top, paragraph_rows, safe_right, settle_lines, sub)

_NO_STYLE = "{2D5ABB26-0587-4C30-8999-92F81FD0307C}"
_ORDER = ("a:lnL", "a:lnR", "a:lnT", "a:lnB")  # order the schema asks for
_FREE = 2.6  # points PowerPoint wants beside the margins, it widens the first grid column or row otherwise


def _edges(start: float, sizes: List[float]) -> List[float]:
    edges = [start]
    for size in sizes:
        edges.append(edges[-1] + size)
    return edges


def _border_map(table: Table) -> Dict[Tuple[int, int, str], Tuple[float, tuple]]:
    """Borders of every grid cell. Both cells at an edge get the same line, PowerPoint draws only one."""
    rows, cols = len(table.row_heights), len(table.col_widths)
    borders = {}
    for cell in table.cells:
        last_row = min(rows, cell.row + cell.row_span)
        last_col = min(cols, cell.col + cell.col_span)
        left, top, right, bottom = cell.borders
        for r in range(cell.row, last_row):
            for (value, col, side, other, other_side) in (
                    (left, cell.col, "a:lnL", cell.col - 1, "a:lnR"),
                    (right, last_col - 1, "a:lnR", last_col, "a:lnL")):
                if value:
                    borders[r, col, side] = value
                    borders.setdefault((r, other, other_side), value)
        for c in range(cell.col, last_col):
            for (value, row, side, other, other_side) in (
                    (top, cell.row, "a:lnT", cell.row - 1, "a:lnB"),
                    (bottom, last_row - 1, "a:lnB", last_row, "a:lnT")):
                if value:
                    borders[row, c, side] = value
                    borders.setdefault((other, c, other_side), value)
    # PowerPoint takes all borders of a merged cell from its first grid cell
    for cell in table.cells:
        if cell.row_span > 1 or cell.col_span > 1:
            last_row = min(rows, cell.row + cell.row_span) - 1
            last_col = min(cols, cell.col + cell.col_span) - 1
            for side, position in (("a:lnR", (cell.row, last_col)), ("a:lnB", (last_row, cell.col))):
                if (*position, side) in borders:
                    borders[cell.row, cell.col, side] = borders[(*position, side)]
    return borders


def _shrunk(p: Paragraph, factor: float) -> Paragraph:
    """The paragraph with smaller letters."""
    def run(r: Run) -> Run:
        return replace(r, size=r.size * factor, spacing_only=r.spacing_only * factor)

    lines = [Line([run(r) for r in line.runs], line.box, line.baseline, line.hard_break) for line in p.lines]
    return replace(p, lines=lines, marker=[run(r) for r in p.marker] if p.marker else None)


def _fit(paragraphs: List[Paragraph], top: float, bottom: float) -> Tuple[List[Placed], float, float]:
    """Places the text in a cell; returns it with the top and the bottom of the text."""
    for step in range(12):
        source = paragraphs if not step else [_shrunk(p, 1 - 0.04 * step) for p in paragraphs]
        start = max(top, min(natural_top(source[0]), bottom))
        items, end = compose(source, start)
        over = end - bottom
        if over > 0.05 and len(items) == 1 and len(items[0].rows) == 1:
            # One line: a lower line box around the same baseline
            item, row = items[0], items[0].rows[0]
            for percent in range(100, 74, -1):
                item.percent, item.before = percent / 100, 0.0
                start = max(top, row.baseline - first_baseline(row.font, item.percent) * row.size)
                end = start + item.height
                if end <= bottom + 0.05:
                    break
            over = end - bottom
        if over <= 0.05:
            break
        shift = min(over, start - top)
        if shift >= over - 0.05 and shift <= 1.0:
            return items, start - shift, end - shift
    return items, start, end


def _margins(left: float, right: float, box, room: float) -> Tuple[float, float]:
    """Left and right margin for text from left to right that a grid column can hold."""
    after = min(max(0.0, box[2] - right), room)
    return min(max(0.0, left - box[0]), room - after), after


def _anchor(valign: str, above: float, below: float, room: float) -> Tuple[str, float, float]:
    """Anchor, top and bottom margin that keep the text at its place."""
    choices = {"top": ("t", above, 0.0), "bottom": ("b", 0.0, below),
               "middle": ("ctr", max(0.0, above - below), max(0.0, below - above))}
    best = choices.get(valign, choices["top"])
    if sum(best[1:]) > room:
        best = min(choices.values(), key=lambda c: c[1] + c[2])
    return best[0], min(best[1], room), min(best[2], room)


def _add_cell(row, cell: Optional[Cell], box, first, borders, position, spans, link_id) -> None:
    """box: the whole (merged) cell; first: width and height of its first grid cell."""
    tc = sub(row, "a:tc", **spans)
    body = sub(tc, "a:txBody")
    sub(body, "a:bodyPr")
    sub(body, "a:lstStyle")
    margins, anchor = dict(marL=0, marR=0, marT=0, marB=0), "t"
    paragraphs = [p for p in cell.paragraphs if paragraph_rows(p)] if cell else []
    if paragraphs:
        x0, y0, x1, y1 = box
        items, top, bottom = _fit(paragraphs, y0, y1)
        room = max(0.0, first[0] - _FREE)
        fixed = [i.paragraph.box[2] for i in items if is_fixed(i.paragraph, i.rows)]
        right = min(x1, max(fixed or [safe_right(i.paragraph, i.rows) for i in items]))
        if not fixed and all(len(i.rows) == 1 for i in items):
            right = x1
        if x1 - right > room:
            right = x1 - room
            for item in items:
                p = item.paragraph
                if p.align == "right" and len(item.rows) == 1:
                    start = p.lines[0].box[0]
                    item.paragraph = replace(p, align="left", box=(start, *p.box[1:]), first_indent=0.0)
        left = max(x0, min(left_edge(i.paragraph) for i in items))
        for item in items:
            settle_lines(item.paragraph, item.rows, right)
            if item.paragraph.align == "center":
                left = max(x0, min(left, item.paragraph.box[0] + item.paragraph.box[2] - right))
        before, after = _margins(left, right, box, room)
        for item in items:
            add_paragraph(body, item, x0 + before, x1 - after, link_id)
        anchor, above, below = _anchor(cell.valign, max(0.0, top - y0), max(0.0, y1 - bottom),
                                       max(0.0, first[1] - _FREE) if "rowSpan" in spans else y1 - y0)
        margins = dict(marL=emu(before), marR=emu(after), marT=emu(above), marB=emu(below))
    else:
        add_empty_paragraph(body)
    props = sub(tc, "a:tcPr", anchor=anchor, **margins)
    for side in _ORDER:
        border = borders.get((*position, side))
        if border:
            line = sub(props, side, w=max(1, emu(border[0])), cap="flat", cmpd="sng", algn="ctr")
            add_fill(line, border[1])
            sub(line, "a:prstDash", val="solid")
        else:
            add_fill(sub(props, side, w=0), None)
    add_fill(props, cell.fill if cell else None)


def add_table(parent, table: Table, shape_id: int, link_id=None) -> None:
    """Appends the graphic frame of a table to a shape tree."""
    xs, ys = _edges(table.box[0], table.col_widths), _edges(table.box[1], table.row_heights)
    frame = sub(parent, "p:graphicFrame")
    head = sub(frame, "p:nvGraphicFramePr")
    sub(head, "p:cNvPr", id=shape_id, name=f"Table {shape_id}")
    sub(sub(head, "p:cNvGraphicFramePr"), "a:graphicFrameLocks", noGrp=1)
    sub(head, "p:nvPr")
    xfrm = sub(frame, "p:xfrm")
    sub(xfrm, "a:off", x=emu(xs[0]), y=emu(ys[0]))
    sub(xfrm, "a:ext", cx=emu(xs[-1]) - emu(xs[0]), cy=emu(ys[-1]) - emu(ys[0]))
    data = sub(sub(frame, "a:graphic"), "a:graphicData",
               uri="http://schemas.openxmlformats.org/drawingml/2006/table")
    tbl = sub(data, "a:tbl")
    sub(sub(tbl, "a:tblPr"), "a:tableStyleId").text = _NO_STYLE
    grid = sub(tbl, "a:tblGrid")
    for a, b in zip(xs, xs[1:]):
        sub(grid, "a:gridCol", w=max(1, emu(b) - emu(a)))

    rows, cols = len(table.row_heights), len(table.col_widths)
    owners = {}
    for cell in table.cells:
        for r in range(cell.row, min(rows, cell.row + cell.row_span)):
            for c in range(cell.col, min(cols, cell.col + cell.col_span)):
                owners.setdefault((r, c), cell)
    borders = _border_map(table)
    for r in range(rows):
        tr = sub(tbl, "a:tr", h=max(1, emu(ys[r + 1]) - emu(ys[r])))
        for c in range(cols):
            cell = owners.get((r, c))
            spans, box, content = {}, (xs[c], ys[r], xs[c + 1], ys[r + 1]), cell
            if cell and (cell.row_span > 1 or cell.col_span > 1):
                last_row, last_col = min(rows, cell.row + cell.row_span), min(cols, cell.col + cell.col_span)
                if r == cell.row and last_row - r > 1:
                    spans["rowSpan"] = last_row - r
                if c == cell.col and last_col - c > 1:
                    spans["gridSpan"] = last_col - c
                if c > cell.col:
                    spans["hMerge"] = 1
                if r > cell.row:
                    spans["vMerge"] = 1
                box = (xs[cell.col], ys[cell.row], xs[last_col], ys[last_row])
                if (r, c) != (cell.row, cell.col):
                    content = replace(cell, paragraphs=[])
            first = (xs[c + 1] - xs[c], ys[r + 1] - ys[r])
            _add_cell(tr, content, box, first, borders, (r, c), spans, link_id)
