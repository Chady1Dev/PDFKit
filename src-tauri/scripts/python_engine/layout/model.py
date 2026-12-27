"""
What a PDF page looks like to the Word and PowerPoint writers.

The analysis fills this model, the writers only read it. All lengths are points, all positions
are page coordinates with the origin at the top left of the page as displayed (rotation applied).
Rule numbers (F1, M2, ...) refer to docs/DONUSUM_KURALLARI.md.
"""

from dataclasses import dataclass, field
from typing import List, Optional, Tuple, Union

Box = Tuple[float, float, float, float]  # x0, y0, x1, y1
Color = Tuple[int, int, int]


@dataclass
class Run:
    """Text of one style within a line."""
    text: str  # a leading tab stands for a gap inside the line, see x
    font: str  # one of the standard families, F1
    size: float
    bold: bool = False
    italic: bool = False
    underline: bool = False
    strike: bool = False
    color: Color = (0, 0, 0)
    opacity: float = 1.0
    superscript: bool = False
    subscript: bool = False
    spacing: float = 0.0  # extra points after every character, F4
    scale: float = 1.0  # horizontal scale, F4; writers without it use spacing_only
    spacing_only: float = 0.0  # spacing that reaches the width without scale (PowerPoint)
    link: Optional[str] = None
    highlight: Optional[Color] = None
    x: Optional[float] = None  # left edge on the page; for text starting with a tab: edge after it
    rise: float = 0.0  # points above the baseline (negative: below); size is the real glyph size


@dataclass
class Line:
    runs: List[Run]
    box: Box  # y0 and y1 from the ascent and descent of the standard font
    baseline: float
    hard_break: bool = False  # the writer must break after this line, M2

    @property
    def text(self) -> str:
        return "".join(r.text for r in self.runs)


@dataclass
class Paragraph:
    """Lines are joined by the analysis: a space or a hyphen at a soft line end is already right.
    A last character U+00AD is a hyphen that only exists because the word is divided there."""
    lines: List[Line]
    box: Box  # x1 is the edge where the lines wrap, not the end of the longest line
    align: str = "left"  # left, center, right, justify
    line_height: float = 12.0  # exact distance between baselines, M3
    first_indent: float = 0.0  # relative to box x0; negative for hanging
    marker: Optional[List[Run]] = None  # bullet or number, not repeated in lines, M5
    marker_x: float = 0.0  # left edge of the marker; the text starts at box x0


@dataclass
class Cell:
    row: int
    col: int
    row_span: int = 1
    col_span: int = 1
    paragraphs: List[Paragraph] = field(default_factory=list)
    fill: Optional[Color] = None
    valign: str = "top"  # top, middle, bottom
    # (width, color) or None for left, top, right, bottom
    borders: Tuple[Optional[Tuple[float, Color]], ...] = (None, None, None, None)


@dataclass
class Table:
    box: Box
    col_widths: List[float]
    row_heights: List[float]
    cells: List[Cell]  # only the top left cell of a merged area
    z: int = 0


@dataclass
class Picture:
    box: Box
    data: bytes  # PNG or JPEG, already cropped, masked and turned as displayed
    ext: str
    z: int = 0
    is_drawing: bool = False  # a rendered drawing, never contains text, R3


@dataclass
class Shape:
    """A line or rectangle that stays editable."""
    kind: str  # line, rect, ellipse, round_rect
    box: Box  # for a line: from (x0, y0) to (x1, y1), not normalised
    stroke: Optional[Color] = None
    stroke_width: float = 0.0
    fill: Optional[Color] = None
    opacity: float = 1.0
    dash: bool = False
    z: int = 0
    radius: float = 0.0  # corner of a round_rect


@dataclass
class FreeText:
    """Text outside of the flow: watermark, turned text, label in a drawing."""
    paragraph: Paragraph
    box: Box  # before turning, around the same centre
    angle: float = 0.0  # degrees clockwise
    behind: bool = False
    z: int = 0


Block = Union[Paragraph, Table]


@dataclass
class Column:
    box: Box
    blocks: List[Block]


@dataclass
class Band:
    """A horizontal strip of the page with one or more columns. Bands do not overlap vertically."""
    box: Box
    columns: List[Column]


@dataclass
class Page:
    number: int  # 1-based in the PDF
    width: float
    height: float
    bands: List[Band] = field(default_factory=list)
    header: List[FreeText] = field(default_factory=list)  # repeated at the top edge, S2
    footer: List[FreeText] = field(default_factory=list)
    free: List[FreeText] = field(default_factory=list)
    pictures: List[Picture] = field(default_factory=list)
    shapes: List[Shape] = field(default_factory=list)
    background: Optional[Color] = None


@dataclass
class Document:
    pages: List[Page]
    title: str = ""
