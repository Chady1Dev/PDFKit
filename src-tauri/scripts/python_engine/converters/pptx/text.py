"""
Paragraphs of the page model as PowerPoint text.

Measured in PowerPoint (all three standard families, 8 to 20 pt):
- Spacing in points is rounded to whole points, spacing in percent to whole percent, which is
  finer. A line is percent * 1.2 * (largest size in the line) high, spacing before uses the
  same unit. The rounding is done here, so that it does not add up down the box.
- The first baseline is first_baseline(font, percent) * size below the top of the line.
- The right paragraph margin (marR) is ignored, so the paragraphs of a box share the right edge.
"""

from dataclasses import dataclass, replace
from typing import Callable, List, Optional, Tuple

from lxml import etree
from pptx.oxml.ns import qn

from python_engine.common.progress import clean_xml_text
from python_engine.layout.fonts import text_width
from python_engine.layout.model import Paragraph, Run

EMU = 12700
LINE = 1.2  # height of a line at 100 percent, in font sizes
SCRIPT_SIZE = 2 / 3  # PowerPoint draws raised and lowered text at this part of its size
END_SIZE = 1.0  # size of the empty line that makes PowerPoint stretch the line before it
MIN_PERCENT, MAX_PERCENT = 0.5, 10.0
SOFT_HYPHEN = "\xad"
UNSURE = 0.008  # PowerPoint rounds letter widths, a line comes out this much wider or narrower

_HLINK_COLOR_URI = "{A12FA001-AC4F-418D-AE19-62706E023703}"
_HLINK_COLOR_NS = "http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor"
_ALIGN = {"left": "l", "center": "ctr", "right": "r", "justify": "just"}
_BULLETS = "•◦▪▫●○■□–—-*·‣⁃➢➤✓✔❖◆◇►▶"

LinkId = Optional[Callable[[str], Optional[str]]]


def emu(points: float) -> int:
    return int(round(points * EMU))


def first_baseline(font: str, percent: float) -> float:
    """Distance from the top of a line to its baseline, in font sizes."""
    if font.startswith("Courier"):
        return 0.886 * percent
    if percent > 1:
        return 0.902 * percent
    return max(0.9 * percent, 0.9725 - LINE * (1 - percent))


@dataclass
class Row:
    """One line as PowerPoint will draw it."""
    runs: List[Run]
    baseline: float
    hard: bool  # break after this line
    marker: List[Run]  # number written in front of the text

    @property
    def size(self) -> float:
        return max((r.size for r in self.runs + self.marker if r.text.strip()), default=self.runs[0].size)

    @property
    def font(self) -> str:
        size = self.size
        return next((r.font for r in self.runs + self.marker if r.size == size), "Arial")


def bullet(p: Paragraph) -> Optional[Run]:
    """The marker when PowerPoint can draw it as a bullet."""
    marker = [r for r in p.marker or [] if r.text.strip()]
    if len(marker) == 1 and len(marker[0].text.strip()) == 1 and marker[0].text.strip() in _BULLETS \
            and p.marker_x < p.box[0]:
        return marker[0]
    return None


def paragraph_rows(p: Paragraph) -> List[Row]:
    rows = []
    for i, line in enumerate(p.lines):
        runs = [r for r in line.runs if r.text]
        if i == 0 and p.marker and not runs:
            runs = [replace(p.marker[0], text="")]
        if runs:
            marker = p.marker if i == 0 and p.marker and not bullet(p) else []
            rows.append(Row(runs, line.baseline, line.hard_break, list(marker)))
    if rows:
        rows[-1].hard = False
    return rows


def left_edge(p: Paragraph) -> float:
    """Leftmost position the paragraph needs."""
    edges = [p.box[0], p.box[0] + p.first_indent]
    if p.marker:
        edges.append(p.marker_x)
    return min(edges)


def _width(row: Row, start: float) -> float:
    """Width of the line from start as PowerPoint lays it out, without stretched spaces."""
    end = start
    for run in row.runs:
        text = run.text
        if text.startswith("\t") and run.x is not None:
            end, text = max(end, run.x), text[1:]
        if run is row.runs[-1]:
            text = text.rstrip()
        end += text_width(text, run.font, run.size, run.bold, run.italic, run.spacing_only)
    return end - start


def _next_word(row: Row, following: Row) -> float:
    """Room the first word of the following line would need at the end of this one."""
    width = 0.0
    for run in following.runs:
        text = run.text if width else run.text.lstrip()
        head = text.split(" ")[0]
        width += text_width(head, run.font, run.size, run.bold, run.italic, run.spacing_only)
        if head != text:
            break
    last = row.runs[-1]
    if last.text.endswith(("-", SOFT_HYPHEN)):
        return width
    return width + text_width(" ", last.font, last.size, last.bold, last.italic)


def _start(p: Paragraph, rows: List[Row], row: Row) -> float:
    """Left edge of a line; the first one may hang or be indented."""
    return p.box[0] + (p.first_indent if row is rows[0] and not p.marker else 0.0)


def is_fixed(p: Paragraph, rows: List[Row]) -> bool:
    """The right edge of the text is visible, the box has to end there."""
    return p.align == "right" or p.align == "justify" and (len(rows) > 1 or runs_on(p))


def runs_on(p: Paragraph) -> bool:
    """A justified paragraph whose last line is stretched too: it goes on in the next column or page."""
    return p.align == "justify" and p.lines[-1].box[2] > p.box[2] - 1.5


def safe_right(p: Paragraph, rows: List[Row]) -> float:
    """The narrowest right edge at which no line of the paragraph breaks too early."""
    centre = (p.box[0] + p.box[2]) / 2
    edge = 0.0
    for row in rows:
        start = _start(p, rows, row)
        width = _width(row, start) * (1 + UNSURE)
        edge = max(edge, centre + width / 2 if p.align == "center" else start + width)
    return edge


def loose_lines(p: Paragraph, rows: List[Row], right: float) -> List[Row]:
    """Soft lines that might take the first word of the next line in a box that ends at right."""
    result = []
    for row, following in zip(rows, rows[1:]):
        start = _start(p, rows, row)
        room = 2 * right - p.box[0] - p.box[2] if p.align == "center" else right - start
        if not row.hard and (_width(row, start) + _next_word(row, following)) * (1 - UNSURE) < room:
            result.append(row)
    return result


def settle_lines(p: Paragraph, rows: List[Row], right: float) -> None:
    """Makes the lines break where they do in the PDF, in a box that ends at right."""
    for row in loose_lines(p, rows, right):
        row.hard = True
    if p.align == "center":
        return
    for row in rows:
        start = _start(p, rows, row)
        excess = _width(row, start) * (1 + UNSURE) - (right - start)
        count = sum(len(r.text) for r in row.runs)
        if excess > 0 and count:
            row.runs = [replace(r, spacing_only=r.spacing_only - excess / count) for r in row.runs]


def line_percent(rows: List[Row], line_height: float) -> float:
    """Line spacing that puts the last baseline of the paragraph where it is in the PDF."""
    if len(rows) < 2:
        return 1.0
    distance = rows[-1].baseline - rows[0].baseline
    if distance <= 0:
        distance = line_height * (len(rows) - 1)
    low, high = MIN_PERCENT, MAX_PERCENT
    for _ in range(40):
        middle = (low + high) / 2
        if _baseline_distance(rows, middle) < distance:
            low = middle
        else:
            high = middle
    return round(low, 2)


def _baseline_distance(rows: List[Row], percent: float) -> float:
    first, last = rows[0], rows[-1]
    return (sum(LINE * percent * r.size for r in rows[:-1])
            - first_baseline(first.font, percent) * first.size
            + first_baseline(last.font, percent) * last.size)


@dataclass
class Placed:
    paragraph: Paragraph
    rows: List[Row]
    percent: float
    before: float  # points
    error: float  # how much lower than in the PDF the first baseline comes out

    @property
    def height(self) -> float:
        sizes = sum(r.size for r in self.rows) + (END_SIZE if runs_on(self.paragraph) else 0)
        return self.before + LINE * self.percent * sizes


def natural_top(p: Paragraph) -> float:
    """Top of the text when nothing stands above the paragraph."""
    rows = paragraph_rows(p)
    percent = line_percent(rows, p.line_height)
    return rows[0].baseline - first_baseline(rows[0].font, percent) * rows[0].size


def place(p: Paragraph, cursor: float) -> Placed:
    """Finds the spacing that puts the paragraph at its place below cursor."""
    rows = paragraph_rows(p)
    percent = line_percent(rows, p.line_height)
    first = rows[0]

    def gap() -> float:
        return first.baseline - first_baseline(first.font, percent) * first.size - cursor

    # A single line can give up some of its own height
    while len(rows) == 1 and gap() < 0 and percent > 0.7:
        percent = round(percent - 0.02, 2)
    space = gap()
    unit = LINE * first.size / 100
    return Placed(p, rows, percent, max(0, round(space / unit)) * unit, max(0.0, -space))


def compose(paragraphs: List[Paragraph], top: float) -> Tuple[List[Placed], float]:
    """Places paragraphs below each other; returns them and the bottom of the text."""
    items, cursor = [], top
    for p in paragraphs:
        if paragraph_rows(p):
            items.append(place(p, cursor))
            cursor += items[-1].height
    return items, cursor


# --- XML ---------------------------------------------------------------------------------------


def sub(parent, tag: str, **attributes):
    return etree.SubElement(parent, qn(tag), {k: str(v) for k, v in attributes.items()})


def add_color(parent, color, opacity: float = 1.0) -> None:
    value = sub(parent, "a:srgbClr", val="%02X%02X%02X" % tuple(color))
    if opacity < 0.995:
        sub(value, "a:alpha", val=int(round(max(0.0, opacity) * 100000)))


def add_fill(parent, color, opacity: float = 1.0) -> None:
    if color is None:
        sub(parent, "a:noFill")
    else:
        add_color(sub(parent, "a:solidFill"), color, opacity)


def _style(run: Run) -> tuple:
    return (run.font, run.size, run.bold, run.italic, run.underline, run.strike, run.color, run.opacity,
            run.superscript, run.subscript, run.rise, run.spacing_only, run.highlight,
            run.link if run.underline else None)


def _add_properties(parent, tag: str, run: Run, link_id: LinkId = None) -> None:
    raised = run.superscript or run.subscript
    size = run.size / SCRIPT_SIZE if raised else run.size
    props = sub(parent, tag, sz=min(400000, max(100, int(round(size * 100)))),
                b=int(run.bold), i=int(run.italic))
    if run.underline:
        props.set("u", "sng")
    if run.strike:
        props.set("strike", "sngStrike")
    spacing = int(round(run.spacing_only * 100))
    if spacing:
        props.set("spc", str(max(-400000, min(400000, spacing))))
    if raised:
        rise = run.rise / size if run.rise else 0.3 if run.superscript else -0.25
        props.set("baseline", str(int(round(max(-1.0, min(1.0, rise)) * 100000))))
    add_fill(props, run.color, run.opacity)
    if run.highlight:
        add_color(sub(props, "a:highlight"), run.highlight)
    for family in ("a:latin", "a:ea", "a:cs"):
        sub(props, family, typeface=run.font)
    # PowerPoint underlines every text link; a link without underline becomes a click area instead
    target = link_id(run.link) if link_id and run.link and run.underline else None
    if target:
        click = sub(props, "a:hlinkClick")
        click.set(qn("r:id"), target)
        ext = sub(sub(click, "a:extLst"), "a:ext", uri=_HLINK_COLOR_URI)
        etree.SubElement(ext, "{%s}hlinkClr" % _HLINK_COLOR_NS,
                         nsmap={"ahyp": _HLINK_COLOR_NS}).set("val", "tx")


def _add_run(p, run: Run, text: str, link_id: LinkId) -> None:
    text = clean_xml_text(text).replace("\r", "").replace("\n", " ")
    if text:
        element = sub(p, "a:r")
        _add_properties(element, "a:rPr", run, link_id)
        sub(element, "a:t").text = text


def _add_rows(p, rows: List[Row], link_id: LinkId) -> None:
    """Writes the lines; neighbours of the same style become one run."""
    pending, text = None, ""
    for index, row in enumerate(rows):
        for run in row.runs:
            value = run.text
            if run is row.runs[-1] and (row.hard or index == len(rows) - 1):
                value = value.rstrip()
            if pending is not None and _style(run) != _style(pending):
                _add_run(p, pending, text, link_id)
                text = ""
            pending, text = run, text + value
        if row.hard:
            _add_run(p, pending, text, link_id)
            _add_properties(sub(p, "a:br"), "a:rPr", replace(row.runs[-1], underline=False, link=None))
            pending, text = None, ""
    if pending is not None:
        _add_run(p, pending, text, link_id)


def add_paragraph(body, item: Placed, x0: float, x1: float, link_id: LinkId = None) -> None:
    """Writes the paragraph into a text body that reaches from x0 to x1."""
    source, rows = item.paragraph, item.rows
    p = sub(body, "a:p")
    text_left = max(0.0, source.box[0] - x0)
    first = max(0.0, text_left + source.first_indent)
    if source.marker:
        first = max(0.0, source.marker_x - x0)
    elif source.align == "center":
        # The left margin mirrors what the box has too much on the right
        text_left = first = max(0.0, source.box[0] + source.box[2] - x0 - x1)
    elif source.align == "right":
        text_left = first = 0.0
    props = sub(p, "a:pPr", marL=emu(text_left), indent=emu(first) - emu(text_left),
                algn=_ALIGN.get(source.align, "l"))
    sub(sub(props, "a:lnSpc"), "a:spcPct", val=int(round(item.percent * 100)) * 1000)
    before = item.before / (LINE * rows[0].size)
    sub(sub(props, "a:spcBef"), "a:spcPct", val=min(13200000, int(round(before * 100)) * 1000))
    sub(sub(props, "a:spcAft"), "a:spcPts", val=0)

    point = bullet(source)
    if point:
        add_color(sub(props, "a:buClr"), point.color)
        size = point.size / rows[0].runs[0].size
        sub(props, "a:buSzPct", val=int(max(0.25, min(4.0, size)) * 100000))
        sub(props, "a:buFont", typeface=point.font)
        sub(props, "a:buChar", char=point.text.strip())
    else:
        sub(props, "a:buNone")
    stops = {round(r.x - x0, 1) for row in rows for r in row.runs if r.text.startswith("\t") and r.x is not None}
    if stops:
        tabs = sub(props, "a:tabLst")
        for stop in sorted(s for s in stops if s > 0)[:32]:
            sub(tabs, "a:tab", pos=emu(stop), algn="l")

    for run in rows[0].marker:
        _add_run(p, run, run.text.rstrip() + "\t" if run is rows[0].marker[-1] else run.text, link_id)
    _add_rows(p, rows, link_id)
    end = replace(rows[-1].runs[-1], underline=False, link=None)
    if runs_on(source):
        _add_properties(sub(p, "a:br"), "a:rPr", end)
        end = replace(end, size=END_SIZE, superscript=False, subscript=False)
    _add_properties(p, "a:endParaRPr", end)


def add_empty_paragraph(body) -> None:
    """An empty paragraph that does not make a table row grow."""
    sub(sub(body, "a:p"), "a:endParaRPr", sz=100)
