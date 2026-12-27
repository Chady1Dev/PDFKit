"""
Paragraphs and runs. Vertical positions are followed in twips exactly as Word will add them up,
so a rounding error in one paragraph is taken back by the space before the next one.
"""

import re
from dataclasses import dataclass, field, replace
from typing import Dict, List, Optional, Tuple
from urllib.parse import quote, urlsplit

from python_engine.layout.fonts import text_width
from python_engine.layout.model import Line, Paragraph, Run

from .package import Part, text as xml_text

# Word puts the baseline of a line with exact height here, for every font (measured in Word)
BASELINE = 0.8
# Below this share of the font size, letters lose their tops on the screen
MIN_LINE = 0.95
# What Word makes of superscript and subscript (measured): size and shift relative to the font size
SMALL_SIZE = 0.65
SUPER_RISE = 0.35
SUB_RISE = -0.08
# Word's own widths differ from ours by up to this share of a line; a soft line end needs as much
# room on both sides, otherwise it becomes a fixed one
WRAP_TOLERANCE = 0.003
# Stands for the page number in a header or footer
PAGE_FIELD = "\ue000page\ue000"
# Word makes the spaces of justified text up to this much narrower to pull a word up (measured)
SQUEEZE = 0.25
# A tab filled with dots, as in a table of contents; the text after it ends at the tab stop
LEADER = "\ue001"
_DOTS = re.compile(r"[ \t\xa0]*(?:[.\u2026\u00b7][ \xa0]?){5,}[ \t\xa0]*(?=[^\s.])")
# Some PDFs store line ends as characters of the text; where lines end is decided here
_LINE_ENDS = str.maketrans("", "", "\r\n\v\f")
_LINK_SCHEMES = ("http", "https", "mailto", "tel", "ftp")


def twips(points: float) -> int:
    return round(points * 20)


def hex_color(color: Tuple[int, int, int]) -> str:
    return "%02X%02X%02X" % tuple(max(0, min(255, int(c))) for c in color)


@dataclass
class Block:
    """A paragraph as it goes into the file; spacing and indents in twips."""
    top: float  # page position of the first line, for anchoring objects
    left: float
    right: float
    before: int = 0
    after: int = 0
    line: int = 20
    indent_left: int = 0
    indent_right: int = 0
    first: int = 0  # negative for hanging
    align: str = "left"
    tabs: List[Tuple[int, bool]] = field(default_factory=list)  # place, filled with dots
    content: str = ""
    mark: str = '<w:sz w:val="2"/>'  # style of the paragraph mark
    anchors: List[str] = field(default_factory=list)
    section: str = ""

    def xml(self) -> str:
        tabs = "".join(
            f'<w:tab w:val="right" w:leader="dot" w:pos="{place}"/>' if dots else f'<w:tab w:val="left" w:pos="{place}"/>'
            for place, dots in self.tabs
        )
        indent = ""
        if self.indent_left or self.indent_right or self.first:
            first = f' w:hanging="{-self.first}"' if self.first < 0 else f' w:firstLine="{self.first}"' if self.first else ""
            indent = f'<w:ind w:left="{self.indent_left}" w:right="{self.indent_right}"{first}/>'
        align = {"center": "center", "right": "right", "justify": "both"}.get(self.align)
        return (
            "<w:p><w:pPr>"
            + (f"<w:tabs>{tabs}</w:tabs>" if tabs else "")
            + f'<w:spacing w:before="{self.before}" w:after="{self.after}" w:line="{self.line}" w:lineRule="exact"/>'
            + indent
            + (f'<w:jc w:val="{align}"/>' if align else "")
            + f"<w:rPr>{self.mark}</w:rPr>{self.section}</w:pPr>"
            + "".join(f"<w:r>{anchor}</w:r>" for anchor in self.anchors)
            + self.content
            + "</w:p>"
        )


def spacer(top: float, left: float, right: float, height: int = 20) -> Block:
    """An empty paragraph of an exact height in twips."""
    return Block(top=top, left=left, right=right, line=max(20, height))


def _faded(color, opacity: float) -> str:
    """The colour as it looks on white, for programs that do not know transparent text."""
    return hex_color(tuple(c * opacity + 255 * (1 - opacity) for c in color))


def _small_text(run: Run) -> Tuple[float, str, str]:
    """Font size, w:position and w:vertAlign of superscript and subscript."""
    if not (run.superscript or run.subscript):
        return run.size, "", ""
    base = round(run.size / SMALL_SIZE * 2) / 2
    rise = base * (SUPER_RISE if run.superscript else SUB_RISE)
    if run.rise and abs(run.rise - rise) > 1.2:
        return run.size, f'<w:position w:val="{round(run.rise * 2)}"/>', ""
    kind = "superscript" if run.superscript else "subscript"
    return base, "", f'<w:vertAlign w:val="{kind}"/>'


def run_style(run: Run) -> str:
    """Contents of w:rPr, in schema order."""
    size, position, small = _small_text(run)
    half_points = max(2, round(size * 2))
    parts = [f'<w:rFonts w:ascii="{run.font}" w:hAnsi="{run.font}" w:eastAsia="{run.font}" w:cs="{run.font}"/>']
    if run.bold:
        parts.append("<w:b/><w:bCs/>")
    if run.italic:
        parts.append("<w:i/><w:iCs/>")
    if run.strike:
        parts.append("<w:strike/>")
    see_through = run.opacity < 0.99
    if see_through or tuple(run.color) != (0, 0, 0):
        parts.append(f'<w:color w:val="{_faded(run.color, run.opacity)}"/>')
    if twips(run.spacing):
        parts.append(f'<w:spacing w:val="{twips(run.spacing)}"/>')
    if round(run.scale * 100) != 100:
        parts.append(f'<w:w w:val="{round(run.scale * 100)}"/>')
    parts.append(position)
    parts.append(f'<w:sz w:val="{half_points}"/><w:szCs w:val="{half_points}"/>')
    if run.underline:
        parts.append('<w:u w:val="single"/>')
    if run.highlight:
        parts.append(f'<w:shd w:val="clear" w:color="auto" w:fill="{hex_color(run.highlight)}"/>')
    parts.append(small)
    if see_through:
        parts.append(
            f'<w14:textFill><w14:solidFill><w14:srgbClr w14:val="{hex_color(run.color)}">'
            f'<w14:alpha w14:val="{round((1 - run.opacity) * 100000)}"/></w14:srgbClr></w14:solidFill></w14:textFill>'
        )
    return "".join(parts)


def _run_text(value: str) -> str:
    """Text of a run; tabs, line breaks and soft hyphens have elements of their own."""
    out, plain = [], []

    def flush():
        if plain:
            out.append(f'<w:t xml:space="preserve">{xml_text("".join(plain))}</w:t>')
            plain.clear()

    special = {"\t": "<w:tab/>", LEADER: "<w:tab/>", "\n": "<w:br/>", "\xad": "<w:softHyphen/>"}
    for char in value:
        if char in special:
            flush()
            out.append(special[char])
        else:
            plain.append(char)
    flush()
    return "".join(out)


def _safe_link(url: Optional[str]) -> Optional[str]:
    """Word calls a file damaged when a link is not a valid address."""
    if not url:
        return None
    try:
        parts = urlsplit(url.strip())
        parts.port  # raises for a wrong port
    except ValueError:
        return None
    if parts.scheme.lower() not in _LINK_SCHEMES or not (parts.netloc or parts.path):
        return None
    return quote(url.strip(), safe="%/:=&?~#+!$,;'@()*[]")


def runs_xml(runs: List[Run], part: Part) -> str:
    """Neighbours with the same look become one run, so the text stays easy to edit."""
    pieces: List[List] = []  # style, link, text
    for run in runs:
        if not run.text:
            continue
        style, link = run_style(run), _safe_link(run.link)
        if pieces and pieces[-1][:2] == [style, link]:
            pieces[-1][2] += run.text
        else:
            pieces.append([style, link, run.text])
    out = []
    for style, link, value in pieces:
        run = "".join(_field_or_text(style, piece) for piece in _split_field(value))
        if link:
            run = f'<w:hyperlink r:id="{part.link(link)}" w:history="1">{run}</w:hyperlink>'
        out.append(run)
    return "".join(out)


def _split_field(value: str) -> List[str]:
    pieces = value.split(PAGE_FIELD)
    out = [pieces[0]]
    for piece in pieces[1:]:
        out += [PAGE_FIELD, piece]
    return [p for p in out if p]


def _field_or_text(style: str, value: str) -> str:
    if value != PAGE_FIELD:
        return f"<w:r><w:rPr>{style}</w:rPr>{_run_text(value)}</w:r>"
    run = "<w:r><w:rPr>" + style + "</w:rPr>{}</w:r>"
    return (
        run.format('<w:fldChar w:fldCharType="begin"/>')
        + run.format('<w:instrText xml:space="preserve"> PAGE </w:instrText>')
        + run.format('<w:fldChar w:fldCharType="separate"/>')
        + run.format("<w:t>1</w:t>")
        + run.format('<w:fldChar w:fldCharType="end"/>')
    )


# --- measuring ------------------------------------------------------------------------------


def _width(run: Run, value: str) -> float:
    return text_width(value, run.font, run.size, run.bold, run.italic, run.spacing, run.scale) if value else 0.0


def _line_end(line: Line, start: float) -> float:
    """Where the line ends when Word sets it from the given place, with natural spaces."""
    x = start
    for run in line.runs:
        value = run.text
        if value == LEADER:
            return run.x
        if value.startswith("\t"):
            value = value[1:]
            if run.x is not None:
                x = max(x, run.x)
        x += _width(run, value.replace("\t", " "))
    return x


def _first_word(line: Line) -> float:
    """Width of what Word would try to pull up to the line above."""
    width = 0.0
    for run in line.runs:
        for i, char in enumerate(run.text):
            if char in " \t":
                return width + _width(run, run.text[:i])
            if char in "-\u2013\u2014\xad" and i:
                return width + _width(run, run.text[:i + 1])
        width += _width(run, run.text)
    return width


def _stripped(line: Line) -> Line:
    """The line without the space at its end."""
    runs = list(line.runs)
    while runs:
        value = runs[-1].text.rstrip(" \xa0")
        if value:
            runs[-1] = replace(runs[-1], text=value)
            break
        runs.pop()
    return replace(line, runs=runs)


def _tab_stops(line: Line) -> List[float]:
    return [run.x for run in line.runs if run.text[:1] in ("\t", LEADER) and run.x is not None]


def _cut(runs: List[Run], start: int, end: int) -> List[Run]:
    """The runs of a part of the text."""
    out, position = [], 0
    for run in runs:
        value = run.text[max(0, start - position):max(0, end - position)]
        if value:
            out.append(replace(run, text=value))
        position += len(run.text)
    return out


def _with_leader(line: Line) -> Line:
    """Typed dots between a title and its page number become one tab."""
    text = line.text
    found = list(_DOTS.finditer(text))
    if len(found) != 1 or "\t" in text[found[0].end():]:
        return line
    start, end = found[0].span()
    dots = _cut(line.runs, start, end)
    tab = replace(dots[-1], text=LEADER, x=line.box[2], spacing=0.0, scale=1.0, underline=False)
    # Whatever follows on the same line would be pulled in front of the tab stop
    return replace(line, runs=[*_cut(line.runs, 0, start), tab, *_cut(line.runs, end, len(text))], hard_break=True)


def _reaches_stops(line: Line, start: float, stops: List[float]) -> bool:
    """True when every tab of the line lands where it should with these tab stops."""
    x = start
    for run in line.runs:
        value = run.text
        if value == LEADER:
            return not any(x + 0.05 < s < run.x - 0.5 for s in stops)
        if value.startswith("\t") and run.x is not None:
            following = [s for s in stops if s > x + 0.05]
            if not following or abs(following[0] - run.x) > 0.5:
                return False
            x, value = run.x, value[1:]
        x += _width(run, value)
    return True


def _without_dead_tabs(line: Line, start: float) -> Line:
    """A tab whose target is already passed would jump to the next stop: a space takes its place."""
    x, runs = start, []
    for run in line.runs:
        value = run.text
        if value == LEADER:
            return replace(line, runs=runs + line.runs[len(runs):])
        if value.startswith("\t"):
            if run.x is not None and run.x > x + 0.5:
                x = run.x
                value = value[1:]
            else:
                run = replace(run, text=" " + value[1:])
                value = run.text
        x += _width(run, value)
        runs.append(run)
    return replace(line, runs=runs)


def _left_edge(paragraph: Paragraph) -> float:
    """Where lines after the first one start; some lists go back below their marker."""
    if paragraph.marker and len(paragraph.lines) > 1:
        return min(paragraph.box[0], min(line.box[0] for line in paragraph.lines[1:]))
    return paragraph.box[0]


def _start(paragraph: Paragraph, index: int) -> float:
    if paragraph.marker:
        return paragraph.box[0] if index == 0 else _left_edge(paragraph)
    return paragraph.box[0] + (paragraph.first_indent if index == 0 else 0.0)


def _pieces(paragraph: Paragraph) -> List[Paragraph]:
    """
    Splits a paragraph where one Word paragraph cannot show it: rows of tabbed text, tab stops
    that disturb each other, entries of a table of contents, a short line inside justified text,
    uneven line distances.
    """
    lines = paragraph.lines
    if paragraph.align in ("left", "justify"):
        lines = [_with_leader(line) for line in lines]
    lines = [_without_dead_tabs(line, _start(paragraph, i)) for i, line in enumerate(lines)]
    pieces: List[List[Line]] = [[]]
    stops: List[float] = []
    for i, line in enumerate(lines):
        rows = i > 0 and _tab_stops(line) and _tab_stops(lines[i - 1])
        if pieces[-1] and (lines[i - 1].hard_break or rows):
            above = pieces[-1]
            merged = sorted(set(stops + _tab_stops(line)))
            clash = merged and not all(
                _reaches_stops(lines[k], _start(paragraph, k), merged) for k in range(i - len(above), i + 1)
            )
            short = paragraph.align == "justify" and above[-1].box[2] < paragraph.box[2] - 3
            entry = any(run.text == LEADER for run in above[-1].runs)
            expected = above[0].baseline + len(above) * paragraph.line_height
            if rows or clash or short or entry or abs(line.baseline - expected) > 1.5:
                pieces.append([])
                stops = []
        pieces[-1].append(line)
        stops = sorted(set(stops + _tab_stops(line)))
    out = []
    for number, group in enumerate(pieces):
        first = number == 0
        out.append(replace(
            paragraph, lines=group,
            marker=paragraph.marker if first else None,
            box=paragraph.box if first else (_left_edge(paragraph), *paragraph.box[1:]),
            first_indent=paragraph.first_indent if first else 0.0,
        ))
    return out


# --- layout ---------------------------------------------------------------------------------


def _spaces(line: Line) -> float:
    """Width of all spaces of a line."""
    return sum(_width(run, " ") * run.text.count(" ") for run in line.runs)


def _even_spacing(paragraph: Paragraph) -> Paragraph:
    """
    Letter spacing fitted line by line cuts the text into one run per line. Where the lines are
    nearly alike they all get the middle value of the paragraph.
    """
    looks: Dict[Tuple, List[Run]] = {}
    for line in paragraph.lines:
        for run in line.runs:
            if run.text[:1] not in ("\t", LEADER):
                looks.setdefault((run.font, run.size, run.bold, run.italic, round(run.scale, 2)), []).append(run)
    middle = {}
    for look, runs in looks.items():
        values = sorted(run.spacing for run in runs)
        middle[look] = values[len(values) // 2]
    # Justified lines end at the edge anyway
    allowed = 4.0 if paragraph.align == "justify" else 2.0
    lines = []
    for line in paragraph.lines:
        runs = []
        for run in line.runs:
            value = middle.get((run.font, run.size, run.bold, run.italic, round(run.scale, 2)))
            runs.append(run if value is None or run.text[:1] in ("\t", LEADER) else replace(run, spacing=value))
        change = sum((new.spacing - old.spacing) * len(old.text) for new, old in zip(runs, line.runs))
        lines.append(replace(line, runs=runs) if abs(change) <= allowed else line)
    return replace(paragraph, lines=lines)


def _spaced_to_flow(paragraph: Paragraph) -> Paragraph:
    """
    Justified text in another font may let one more word into a line. A little letter spacing for
    the whole paragraph is better than fixed line breaks, which spoil the text when it is edited.
    """
    if paragraph.align != "justify" or len(paragraph.lines) < 2:
        return paragraph
    fewest = sum(_wrap(paragraph, 0.0)[1])
    if not fewest:
        return paragraph
    best = paragraph
    left, width = _left_edge(paragraph), paragraph.box[2] - _left_edge(paragraph)
    for step in (0.05, -0.05, 0.1, -0.1, 0.15, 0.2, 0.25, 0.3):
        lines = [
            replace(line, runs=[replace(run, spacing=run.spacing + step) for run in line.runs]) for line in paragraph.lines
        ]
        trial = replace(paragraph, lines=lines)
        too_long = any(
            _line_end(_stripped(line), _start(trial, i)) - left > width + SQUEEZE / 2 * _spaces(line)
            for i, line in enumerate(lines)
        )
        breaks = sum(_wrap(trial, 0.0)[1])
        if not too_long and breaks < fewest:
            best, fewest = trial, breaks
        if not fewest:
            break
    return best


def _wrap(paragraph: Paragraph, available: float) -> Tuple[float, List[bool]]:
    """
    Text width that lets Word end the lines where the PDF does, and for every line whether a
    fixed line break is still needed.
    """
    lines = paragraph.lines
    left = _left_edge(paragraph)
    ends, limits = [], []
    for i, line in enumerate(lines):
        start = _start(paragraph, i)
        ends.append(_line_end(_stripped(line), start) - left)
        limits.append(_line_end(line, start) - left + _first_word(lines[i + 1]) if i + 1 < len(lines) else 0.0)
    if paragraph.align == "justify":
        limits = [limit - SQUEEZE * _spaces(line) for limit, line in zip(limits, lines)]
    tolerance = 0.3 + WRAP_TOLERANCE * max(ends)
    lowest = max(ends) + tolerance
    breaks = [line.hard_break and i + 1 < len(lines) for i, line in enumerate(lines)]
    soft = [limits[i] - tolerance for i in range(len(lines) - 1) if not breaks[i]]
    highest = min(soft) if soft else float("inf")

    if paragraph.align == "justify":
        width = paragraph.box[2] - left
        if len(lines) == 1 and width < lowest:
            width = lowest
    elif lowest <= available <= highest:
        width = available
    elif highest >= lowest:
        width = lowest + min((highest - lowest) / 2, 6.0)
    else:
        width = lowest
    for i in range(len(lines) - 1):
        if limits[i] - tolerance < width:
            breaks[i] = True
    return width, breaks


def ends_stretched(paragraph: Paragraph) -> bool:
    """True when the last line of justified text was spread to the full width as well."""
    last = _stripped(paragraph.lines[-1])
    edge = paragraph.box[2]
    return " " in last.text and abs(last.box[2] - edge) < 1.0 and _line_end(last, paragraph.box[0]) < edge - 1.0


def _content(paragraph: Paragraph, breaks: List[bool]) -> List[Run]:
    runs: List[Run] = []
    for i, line in enumerate(paragraph.lines):
        last = i == len(paragraph.lines) - 1
        fixed = breaks[i] and not last
        kept = _stripped(line).runs if fixed or last else list(line.runs)
        # An optional hyphen is only drawn where Word wraps; anywhere else it has to be a real one
        wraps = bool(kept) and not fixed and not last and kept[-1].text.endswith("\xad")
        for run in kept:
            value = run.text.translate(_LINE_ENDS).replace("\xad", "-")
            runs.append(replace(run, text=value[:-1] + "\xad" if wraps and run is kept[-1] else value))
        if fixed and runs:
            runs.append(replace(runs[-1], text="\n"))
    return runs


def _piece_block(paragraph: Paragraph, part: Part, left: float, right: float, y: int) -> Block:
    size = max((run.size for line in paragraph.lines for run in line.runs), default=10.0)
    height = max(paragraph.line_height, 1.0)
    baseline = paragraph.lines[0].baseline
    room = (baseline - y / 20) / BASELINE
    if room < height and len(paragraph.lines) == 1:
        height = max(room, min(height, size * MIN_LINE))
    line = max(20, twips(height))
    before = max(0, twips(baseline) - round(line * BASELINE) - y)

    x0, x1 = _left_edge(paragraph), paragraph.box[2]
    # The box may be as wide as the cell or column: the lines show where the text really is
    if paragraph.align == "right":
        x1 = max(l.box[2] for l in paragraph.lines)
    if paragraph.align == "center":
        middle = sum(l.box[0] + l.box[2] for l in paragraph.lines) / 2 / len(paragraph.lines)
        available = 2 * min(middle - left, right - middle)
        width, breaks = _wrap(paragraph, available)
        text_left, text_right = middle - width / 2, middle + width / 2
    elif paragraph.align == "right":
        width, breaks = _wrap(paragraph, x1 - left)
        text_left, text_right = x1 - width, x1
    else:
        width, breaks = _wrap(paragraph, right - x0)
        text_left, text_right = x0, x0 + width

    block = Block(
        top=(y + before) / 20, left=min(x0, paragraph.marker_x) if paragraph.marker else x0, right=x1,
        before=before, line=line, align=paragraph.align,
        indent_left=twips(text_left - left), indent_right=twips(right - text_right),
    )
    if paragraph.align != "justify" and 0 <= block.indent_right <= 1:
        block.indent_right = 0
    stops = {s for l in paragraph.lines for s in _tab_stops(l)}
    runs = _content(paragraph, breaks)
    if paragraph.marker:
        marker = _stripped(Line(paragraph.marker, paragraph.box, baseline)).runs
        marker_end = paragraph.marker_x + sum(_width(run, run.text) for run in marker)
        text_start = paragraph.box[0]
        gap = "\t" if marker_end < text_start - 0.3 else " "
        block.first = twips(paragraph.marker_x - x0)
        stops.add(text_start)
        runs = marker + [replace(marker[-1], text=gap, underline=False)] + runs if marker else runs
    elif paragraph.align in ("left", "justify"):
        block.first = twips(paragraph.first_indent)
    leaders = {run.x for l in paragraph.lines for run in l.runs if run.text == LEADER}
    block.tabs = sorted({(twips(s - left), s in leaders) for s in stops})
    block.content = runs_xml(runs, part)
    if runs:
        block.mark = run_style(replace(
            runs[-1], underline=False, highlight=None, opacity=1.0, superscript=False, subscript=False
        ))
    return block


def paragraph_blocks(paragraph: Paragraph, part: Part, left: float, right: float, y: int) -> Tuple[List[Block], int]:
    """
    Word paragraphs for one paragraph of the model, inside the text area from left to right,
    starting at height y (twips). Returns them with the height reached.
    """
    blocks = []
    if not any(line.text.strip() for line in paragraph.lines) and not paragraph.marker:
        return blocks, y
    for piece in _pieces(paragraph):
        piece = _spaced_to_flow(_even_spacing(piece))
        block = _piece_block(piece, part, left, right, y)
        y += block.before + block.line * len(piece.lines)
        blocks.append(block)
    return blocks, y
