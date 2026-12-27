"""
Tables with the measures of the PDF. Word draws the left and top line of a cell inside of the
cell edge, so the grid is moved by half a line; every row also grows by the line above it.
"""

from dataclasses import replace
from typing import Dict, List, Optional, Tuple

from python_engine.layout.model import Cell, Table

from .package import Part
from .text import MIN_LINE, hex_color, paragraph_blocks, spacer, twips

_LARGEST_MARGIN = 6.0


def _starts(first: float, lengths: List[float]) -> List[float]:
    out = [first]
    for length in lengths:
        out.append(out[-1] + length)
    return out


def _line_widths(table: Table) -> List[float]:
    """Width of the horizontal line above every row, and below the last one."""
    widths = [0.0] * (len(table.row_heights) + 1)
    for cell in table.cells:
        for border, row in ((cell.borders[1], cell.row), (cell.borders[3], cell.row + cell.row_span)):
            if border and row < len(widths):
                widths[row] = max(widths[row], _eighths(border[0]) / 8)
    return widths


def _eighths(width: float) -> int:
    """Word knows lines from a quarter to six points."""
    return max(2, min(48, round(width * 8)))


def _border(name: str, border: Optional[Tuple[float, Tuple[int, int, int]]]) -> str:
    if not border:
        return ""
    return f'<w:{name} w:val="single" w:sz="{_eighths(border[0])}" w:space="0" w:color="{hex_color(border[1])}"/>'


def _borders(cell: Cell, first: bool, last: bool) -> str:
    left, top, right, bottom = cell.borders
    inner = (
        (_border("top", top) if first else "") + _border("left", left)
        + (_border("bottom", bottom) if last else "") + _border("right", right)
    )
    return f"<w:tcBorders>{inner}</w:tcBorders>" if inner else ""


def _horizontal_margins(cell: Cell, x0: float, x1: float) -> Tuple[float, float]:
    lefts = [min(p.box[0], p.marker_x) if p.marker else p.box[0] for p in cell.paragraphs]
    rights = [p.box[2] for p in cell.paragraphs]
    if not lefts:
        return 0.0, 0.0
    smallest = max(cell.borders[0][0] / 2 if cell.borders[0] else 0.0, 0.0)
    left = max(smallest, min(_LARGEST_MARGIN, min(lefts) - x0))
    right = max(0.0, min(_LARGEST_MARGIN, x1 - max(rights)))
    if all(p.align == "center" for p in cell.paragraphs):
        left = right = max(smallest, min(left, right))
    return left, right


def _fitted(cell: Cell, room: float) -> List:
    """Line heights are reduced when the lines are higher than the cell, so the row cannot grow."""
    height = sum(p.line_height * len(p.lines) for p in cell.paragraphs)
    if height <= room or height <= 0:
        return cell.paragraphs
    share = room / height
    out = []
    for p in cell.paragraphs:
        size = max((r.size for line in p.lines for r in line.runs), default=p.line_height)
        out.append(replace(p, line_height=max(p.line_height * share, min(p.line_height, size * MIN_LINE))))
    return out


def _cell_content(cell: Cell, part: Part, x0: float, x1: float, top: float, bottom: float) -> Tuple[str, str]:
    """Paragraphs of a cell between its lines, and the vertical alignment."""
    room = bottom - top
    if not cell.paragraphs:
        return spacer(top, x0, x1, min(240, twips(room) - 10)).xml(), ""
    paragraphs = _fitted(cell, room)
    start = twips(top)
    y, blocks = start, []
    for paragraph in paragraphs:
        new, y = paragraph_blocks(paragraph, part, x0, x1, y)
        blocks += new
    if not blocks:
        return spacer(top, x0, x1, min(240, twips(room) - 10)).xml(), ""

    # Space above the text gives way before the row grows
    excess = y - twips(bottom)
    for block in blocks:
        if excess <= 0:
            break
        cut = min(excess, block.before)
        block.before -= cut
        excess -= cut
        y -= cut

    align = ""
    if cell.valign in ("middle", "bottom"):
        above, below = blocks[0].before, max(0, twips(bottom) - y)
        blocks[0].before = 0
        if cell.valign == "middle":
            # The rest keeps the text where the PDF has it, Word centres only the lines
            blocks[0].before, blocks[-1].after = max(0, above - below), max(0, below - above)
            align = "center"
        else:
            blocks[-1].after = below
            align = "bottom"
    return "".join(b.xml() for b in blocks), align


def table_xml(table: Table, part: Part, left: float) -> Tuple[str, int, int]:
    """
    The table for a text area starting at left. Returns the XML, the page position of its upper
    edge and its height, both in twips.
    """
    columns = _starts(table.box[0], table.col_widths)
    rows = _starts(table.box[1], table.row_heights)
    lines = _line_widths(table)
    count_rows, count_columns = len(table.row_heights), len(table.col_widths)

    owner: Dict[Tuple[int, int], Cell] = {}
    for cell in table.cells:
        for r in range(cell.row, min(count_rows, cell.row + cell.row_span)):
            for c in range(cell.col, min(count_columns, cell.col + cell.col_span)):
                owner.setdefault((r, c), cell)

    edge = max((c.borders[0][0] for c in table.cells if c.col == 0 and c.borders[0]), default=0.0)
    grid = [twips(b) - twips(a) for a, b in zip(columns, columns[1:])]
    top = twips(rows[0] - lines[0] / 2)
    height = twips(lines[0])
    body = []
    for r in range(count_rows):
        row_height = max(20, twips(rows[r + 1]) - twips(rows[r]) - twips((lines[r] + lines[r + 1]) / 2))
        height += row_height + twips(lines[r + 1])
        cells, c = [], 0
        while c < count_columns:
            cell = owner.get((r, c)) or Cell(row=r, col=c)
            last_row = min(count_rows, cell.row + cell.row_span) - 1
            end = c + 1
            while end < count_columns and owner.get((r, end)) is cell:
                end += 1
            x0, x1 = columns[c], columns[end]
            margin_left, margin_right = _horizontal_margins(cell, x0, x1)
            content, align = "", ""
            if r == cell.row:
                content, align = _cell_content(
                    cell, part, x0 + margin_left, x1 - margin_right,
                    rows[r] + lines[r] / 2, rows[last_row + 1] - lines[last_row + 1] / 2,
                )
            merge = ""
            if cell.row_span > 1:
                merge = '<w:vMerge w:val="restart"/>' if r == cell.row else "<w:vMerge/>"
            cells.append(
                f'<w:tc><w:tcPr><w:tcW w:w="{sum(grid[c:end])}" w:type="dxa"/>'
                + (f'<w:gridSpan w:val="{end - c}"/>' if end - c > 1 else "")
                + merge
                + _borders(cell, r == cell.row, r == last_row)
                + (f'<w:shd w:val="clear" w:color="auto" w:fill="{hex_color(cell.fill)}"/>' if cell.fill else "")
                + f'<w:tcMar><w:left w:w="{twips(margin_left)}" w:type="dxa"/>'
                f'<w:right w:w="{twips(margin_right)}" w:type="dxa"/></w:tcMar>'
                + (f'<w:vAlign w:val="{align}"/>' if align else "")
                + "</w:tcPr>"
                + (content or spacer(rows[r], x0, x1).xml())
                + "</w:tc>"
            )
            c = end
        body.append(
            f'<w:tr><w:trPr><w:cantSplit/><w:trHeight w:val="{row_height}" w:hRule="atLeast"/></w:trPr>'
            + "".join(cells) + "</w:tr>"
        )
    xml = (
        f'<w:tbl><w:tblPr><w:tblW w:w="{sum(grid)}" w:type="dxa"/>'
        f'<w:tblInd w:w="{twips(table.box[0] - edge / 2 - left)}" w:type="dxa"/>'
        '<w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>'
        '<w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>'
        + "".join(f'<w:gridCol w:w="{w}"/>' for w in grid)
        + "</w:tblGrid>" + "".join(body) + "</w:tbl>"
    )
    return xml, top, height
