"""
Writes the page model as a Word document. Every PDF page starts its own section with the exact
page size; bands with several columns are continuous sections with columns of their own.
Rules: docs/DONUSUM_KURALLARI.md.
"""

import re
from collections import Counter
from dataclasses import fields, is_dataclass, replace
from typing import Callable, Dict, List, Optional, Tuple

from python_engine.layout.model import (
    Column, Document, FreeText, Page, Paragraph, Picture, Shape, Table,
)

from .drawing import Drawings
from .package import Package, Part
from .repeated import PagePlan, Running, plan_pages, running_lines
from .tables import table_xml
from .text import BASELINE, Block, ends_stretched, paragraph_blocks, spacer, twips

_LARGEST_PAGE = 1584.0  # 22 inches, the limit of Word
_SPARE = 14.0  # room below the last line, so a small difference never makes a new page
_NEAR_BOTTOM = 36.0
_COLUMN_GAP = 2.0
_BREAK = 20  # twips a column break takes, below its own column and above the next one


class Flow:
    """Blocks from top to bottom inside a text area, with the height Word will have reached."""

    def __init__(self, part: Part, left: float, right: float, top: int):
        self.part, self.left, self.right = part, left, right
        self.y = top  # twips
        self.parts: List[object] = []  # Block or finished table XML

    def paragraph(self, paragraph: Paragraph) -> None:
        blocks, self.y = paragraph_blocks(paragraph, self.part, self.left, self.right, self.y)
        self.parts += blocks

    def table(self, table: Table) -> None:
        xml, top, height = table_xml(table, self.part, self.left)
        gap = top - self.y
        last = self.parts[-1] if self.parts else None
        if isinstance(last, Block):
            last.after = max(0, gap)
            self.y += last.after
        elif gap >= 20 or last is not None:
            # A table has no space above it, and two tables in a row would grow together
            self._space(max(20, gap))
        self.parts.append(xml)
        self.y += height

    def _space(self, height: int = 20) -> Block:
        block = spacer(self.y / 20, self.left, self.right, height)
        self.parts.append(block)
        self.y += block.line
        return block

    def stretch_last_line(self, blocks: List) -> None:
        """Justified text that goes on over the page: Word leaves a last line short, a break fills it."""
        paragraph = blocks[-1] if blocks else None
        if not (isinstance(paragraph, Paragraph) and paragraph.align == "justify" and len(paragraph.lines) > 1):
            return
        if self.parts and isinstance(self.parts[-1], Block) and ends_stretched(paragraph):
            self.parts[-1].content += "<w:r><w:br/></w:r>"
            self.y += self.parts[-1].line

    def last_paragraph(self) -> Block:
        """The paragraph that can carry a section end; a table needs one after it."""
        if self.parts and isinstance(self.parts[-1], Block):
            return self.parts[-1]
        return self._space()

    def fit(self, limit: int) -> None:
        """Takes space above the last blocks when the text would leave the page."""
        for block in reversed(self.blocks):
            excess = self.y - limit
            if excess <= 0:
                return
            cut = min(excess, block.before)
            block.before -= cut
            self.y -= cut

    def column_break(self) -> None:
        self._space(_BREAK).content = '<w:r><w:br w:type="column"/></w:r>'

    @property
    def blocks(self) -> List[Block]:
        return [p for p in self.parts if isinstance(p, Block)]

    def xml(self) -> str:
        return "".join(p.xml() if isinstance(p, Block) else p for p in self.parts)


# --- measures of the page content --------------------------------------------------------------


def _top(block) -> float:
    if isinstance(block, Table):
        width = max((c.borders[1][0] for c in block.cells if c.row == 0 and c.borders[1]), default=0.0)
        return block.box[1] - width / 2
    return block.lines[0].baseline - BASELINE * block.line_height if block.lines else block.box[1]


def _bottom(block) -> float:
    if isinstance(block, Table):
        return block.box[3]
    return block.lines[-1].baseline + (1 - BASELINE) * block.line_height if block.lines else block.box[3]


def _left(block) -> float:
    if isinstance(block, Paragraph) and block.marker:
        return min(block.box[0], block.marker_x)
    return block.box[0]


def _text_boxes(page: Page) -> List[Tuple[float, float, float, float]]:
    paragraphs = []
    for band in page.bands:
        for column in band.columns:
            for block in column.blocks:
                if isinstance(block, Table):
                    paragraphs += [p for cell in block.cells for p in cell.paragraphs]
                else:
                    paragraphs.append(block)
    paragraphs += [t.paragraph for t in page.free if not t.behind and not t.angle % 360]
    return [line.box for p in paragraphs for line in p.lines if line.text.strip()]


def _normal(box):
    return min(box[0], box[2]), min(box[1], box[3]), max(box[0], box[2]), max(box[1], box[3])


def _overlap(a, b, least: float = 1.0) -> bool:
    return min(a[2], b[2]) - max(a[0], b[0]) > least and min(a[3], b[3]) - max(a[1], b[1]) > least


def _behind(items: List, boxes: List) -> List[bool]:
    """
    Pictures and shapes under text go behind it, so they can never cover a letter (R4). What lies
    below such an object has to go behind as well to keep the order.
    """
    places = [_normal(item.box) for item in items]
    behind = []
    for item, place in zip(items, places):
        if isinstance(item, FreeText):
            behind.append(item.behind)
        else:
            behind.append(any(_overlap(place, box, 0.0 if isinstance(item, Shape) else 1.0) for box in boxes))
    for upper in range(len(items) - 1, -1, -1):
        if behind[upper]:
            for lower in range(upper):
                if not isinstance(items[lower], FreeText) and _overlap(places[upper], places[lower], 0.0):
                    behind[lower] = True
    return behind


# --- the document ------------------------------------------------------------------------------


class Writer:
    def __init__(self, document: Document):
        self.document = document
        self.package = Package(document.title, _language(document))
        self.drawings = Drawings()
        self._running = {}  # id of a header or footer -> relation
        self._sides = _common_margins(document.pages)

    def write(self, path: str, on_page: Optional[Callable[[int], None]] = None) -> None:
        plans = plan_pages(self.document)
        body: List[str] = []
        shown = {"header": None, "footer": None}
        number = 0
        for i, plan in enumerate(plans):
            number += 1
            references, start = "", None
            for running in (plan.header, plan.footer):
                if running is shown[running.kind]:
                    continue
                if not (running.empty and (shown[running.kind] is None or shown[running.kind].empty)):
                    references += self._reference(running, plan.page)
                shown[running.kind] = running
                if running.first_number is not None and running.first_number != number:
                    start = running.first_number
            if start is not None:
                number = start
            body.append(self._page(plan, references, start, last=i == len(plans) - 1))
            if on_page:
                on_page(i + 1)
        self.package.save(path, "".join(body))

    # headers and footers

    def _reference(self, running: Running, page: Page) -> str:
        if id(running) not in self._running:
            part = self.package.new_part(running.kind)
            self._running[id(running)] = self.package.set_xml(part, self._running_xml(running, part, page))
        return f'<w:{running.kind}Reference w:type="default" r:id="{self._running[id(running)]}"/>'

    def _running_xml(self, running: Running, part: Part, page: Page) -> str:
        left, right = self._sides[id(page)]
        paragraphs, free = running_lines(running.texts)
        flow = Flow(part, left, page.width - right, twips(_top(paragraphs[0])) if paragraphs else 0)
        for paragraph in paragraphs:
            flow.paragraph(paragraph)
        flow.last_paragraph()
        self._place([*running.items, *free], flow.blocks, part, [])
        return flow.xml()

    # pages

    def _page(self, plan: PagePlan, references: str, number: Optional[int], last: bool) -> str:
        page = plan.page
        left, right = self._sides[id(page)]
        bands = [b for b in page.bands if any(c.blocks for c in b.columns)]
        tops = [_top(c.blocks[0]) - _BREAK / 20 * (i > 0) for b in bands for i, c in enumerate(b.columns) if c.blocks]
        top = min(max(0, twips(min(tops))), twips(page.height) - 40) if tops else twips(min(36.0, page.height / 4))

        sections: List[Tuple[List[Flow], str]] = []
        y = top
        for band in bands:
            columns = [c for c in band.columns if c.blocks]
            if len(columns) == 1:
                if not sections or len(sections[-1][0]) > 1:
                    sections.append(([Flow(self.package.document, left, page.width - right, y)], ""))
                flow = sections[-1][0][0]
                for block in columns[0].blocks:
                    flow.table(block) if isinstance(block, Table) else flow.paragraph(block)
                if band is bands[-1]:
                    flow.stretch_last_line(columns[0].blocks)
                y = flow.y
            else:
                flows, layout = self._columns(columns, left, right, page, y)
                sections.append((flows, layout))
                y = max(f.y for f in flows)
        if not sections:
            sections.append(([Flow(self.package.document, left, page.width - right, y)], ""))

        # Every section end sits in a paragraph
        ends = [flows[-1].last_paragraph() for flows, _ in sections]
        for flow in sections[-1][0]:
            flow.fit(twips(page.height))
        y = max(f.y for f in sections[-1][0])
        margins = self._margins(plan, page, top, y / 20, left, right)
        out = []
        blocks = [b for flows, _ in sections for f in flows for b in f.blocks]
        self._place(plan.items, blocks, self.package.document, _text_boxes(page))
        for i, ((flows, layout), end) in enumerate(zip(sections, ends)):
            properties = (
                f'<w:sectPr>{references if i == 0 else ""}<w:type w:val="{"continuous" if i else "nextPage"}"/>'
                + margins
                + (f'<w:pgNumType w:start="{number}"/>' if number is not None and i == 0 else "")
                + layout + "</w:sectPr>"
            )
            final = last and i == len(sections) - 1
            if not final:
                end.section = properties
            out += [f.xml() for f in flows]
            if final:
                out.append(properties)
        return "".join(out)

    def _columns(self, columns: List[Column], left: float, right: float, page: Page, y: int) -> Tuple[List[Flow], str]:
        lefts = [min(_left(b) for b in c.blocks) for c in columns]
        rights = [max(c.box[2], *(b.box[2] for b in c.blocks)) for c in columns]
        lefts[0] = left
        rights[-1] = max(page.width - right, lefts[-1] + 36)
        for i in range(len(columns) - 1):
            rights[i] = max(lefts[i] + 10, min(rights[i], lefts[i + 1] - _COLUMN_GAP))
        flows, sizes = [], []
        for i, column in enumerate(columns):
            flow = Flow(self.package.document, lefts[i], rights[i], y + _BREAK * (i > 0))
            for block in column.blocks:
                flow.table(block) if isinstance(block, Table) else flow.paragraph(block)
            flow.stretch_last_line(column.blocks)
            space = ""
            if i < len(columns) - 1:
                flow.column_break()
                space = f' w:space="{twips(lefts[i + 1]) - twips(rights[i])}"'
            flows.append(flow)
            sizes.append(f'<w:col w:w="{twips(rights[i]) - twips(lefts[i])}"{space}/>')
        return flows, f'<w:cols w:num="{len(columns)}" w:equalWidth="0">{"".join(sizes)}</w:cols>'

    def _margins(self, plan: PagePlan, page: Page, top: int, bottom: float, left: float, right: float) -> str:
        header, footer = 0, 0
        paragraphs, _ = running_lines(plan.header.texts)
        header_end = 0.0
        if paragraphs:
            header = max(0, twips(_top(paragraphs[0])))
            header_end = max(_bottom(p) for p in paragraphs)
        paragraphs, _ = running_lines(plan.footer.texts)
        footer_top = page.height
        if paragraphs:
            footer = max(0, twips(page.height - _flow_end(paragraphs)))
            footer_top = _top(paragraphs[0])
        limit = max(bottom + _SPARE, min(footer_top - 2, page.height - _NEAR_BOTTOM))
        margin_bottom = max(0, twips(page.height - min(limit, page.height)))
        # A negative margin is exact: the header or footer cannot push the text away
        sign_top = "-" if top and header_end > top / 20 - 1 else ""
        sign_bottom = "-" if margin_bottom and footer_top < limit + 1 else ""
        orient = ' w:orient="landscape"' if page.width > page.height else ""
        return (
            f'<w:pgSz w:w="{twips(page.width)}" w:h="{twips(page.height)}"{orient}/>'
            f'<w:pgMar w:top="{sign_top}{top}" w:right="{twips(right)}" w:bottom="{sign_bottom}{margin_bottom}" '
            f'w:left="{twips(left)}" w:header="{header}" w:footer="{footer}" w:gutter="0"/>'
        )

    # objects

    def _place(self, items: List, blocks: List[Block], part: Part, text_boxes: List) -> None:
        """Anchors the objects at the paragraphs next to them, at their place on the page."""
        items = sorted(items, key=lambda item: item.z)
        for z, (item, behind) in enumerate(zip(items, _behind(items, text_boxes)), start=1):
            x0, y0, x1, y1 = _normal(item.box)
            middle = (y0 + y1) / 2

            def distance(block: Block) -> float:
                beside = max(0.0, x0 - block.right, block.left - x1)
                return abs(block.top - middle) + 2 * beside

            block = min(blocks, key=distance)
            if isinstance(item, Picture):
                xml = self.drawings.picture(item, part, z, behind)
            elif isinstance(item, Shape):
                xml = self.drawings.shape(item, z, behind)
            else:
                xml = self._free_text(item, part, z, behind)
            block.anchors.append(xml)

    def _free_text(self, item: FreeText, part: Part, z: int, behind: bool) -> str:
        paragraph = item.paragraph
        x0, y0, x1, y1 = item.box
        top = min([y0] + [_top(paragraph)] if paragraph.lines else [y0])
        bottom = max(y1, _bottom(paragraph)) + 2
        # Growing on all sides keeps the centre, around which the text turns
        grow = max(y0 - top, bottom - y1, 0.0)
        box = (x0 - 4, y0 - grow, x1 + 4, y1 + grow)
        flow = Flow(part, box[0], box[2], twips(box[1]))
        flow.paragraph(paragraph)
        flow.last_paragraph()
        return self.drawings.text_box(box, item.angle, flow.xml(), z, behind)


def _flow_end(paragraphs: List[Paragraph]) -> float:
    """Where Word will be after these paragraphs, starting at the first one."""
    flow = Flow(Package().document, 0.0, 10000.0, twips(_top(paragraphs[0])))
    for paragraph in paragraphs:
        flow.paragraph(paragraph)
    return flow.y / 20


def _side_margins(page: Page) -> Tuple[float, float]:
    """Left and right margin around the text of the page."""
    blocks = [block for band in page.bands for column in band.columns for block in column.blocks]
    if not blocks:
        margin = min(72.0, page.width / 8)
        return margin, margin
    left = max(0.0, min(_left(b) for b in blocks))
    right = max(0.0, page.width - max(b.box[2] for b in blocks))
    # Text of a short line may end far from the edge; equal margins are what the page looks like
    right = min(right, max(left, 0.0))
    return left, right


def _common_margins(pages: List[Page]) -> Dict[int, Tuple[float, float]]:
    """
    Pages of one size that follow each other share the most frequent margins, as in a document
    made by hand. A header used on all of them needs that too. Text further out gets an indent.
    """
    result: Dict[int, Tuple[float, float]] = {}
    start = 0
    while start < len(pages):
        end = start + 1
        while end < len(pages) and _page_size(pages[end]) == _page_size(pages[start]):
            end += 1
        sides = [_side_margins(page) for page in pages[start:end] if page.bands] or [_side_margins(pages[start])]
        left, right = (_most_frequent([side[i] for side in sides]) for i in (0, 1))
        for page in pages[start:end]:
            result[id(page)] = (left, right)
        start = end
    return result


def _page_size(page: Page) -> Tuple[int, int]:
    return round(page.width), round(page.height)


def _most_frequent(values: List[float]) -> float:
    counts = Counter(round(value) for value in values)
    best = min(counts, key=lambda value: (-counts[value], value))
    return next(value for value in values if round(value) == best)


def _language(document: Document) -> str:
    """Language for the spelling check, only when the letters or words are clear."""
    text = " ".join(
        line.text for page in document.pages for band in page.bands for column in band.columns
        for block in column.blocks if isinstance(block, Paragraph) for line in block.lines
    )[:20000]
    letters = sum(c.isalpha() for c in text)
    if letters < 40:
        return ""
    if sum(c in "ğışĞİŞ" for c in text) > letters * 0.02:
        return "tr-TR"
    words = re.findall(r"[a-z]+", text.lower())
    if sum(w in ("the", "and", "of", "to", "in", "is") for w in words) > len(words) * 0.06:
        return "en-US"
    return ""


def _scaled(value, factor: float):
    """A copy of a model object with every length multiplied."""
    unscaled = {"opacity", "scale", "angle", "z", "number", "row", "col", "row_span", "col_span", "color", "fill",
                "stroke", "background", "highlight", "data"}
    if is_dataclass(value):
        return replace(value, **{
            f.name: _scaled(getattr(value, f.name), factor) for f in fields(value) if f.name not in unscaled
        })
    if isinstance(value, float):
        return value * factor
    if isinstance(value, list):
        return [_scaled(v, factor) for v in value]
    if isinstance(value, tuple):
        # (width, colour) of a border, or a box
        if len(value) == 2 and isinstance(value[1], tuple):
            return value[0] * factor, value[1]
        return tuple(_scaled(v, factor) if not isinstance(v, int) or isinstance(v, bool) else v * factor for v in value)
    return value


def write_docx(document: Document, path: str, on_page: Optional[Callable[[int], None]] = None) -> None:
    """Writes the document; on_page is called with the number of finished pages."""
    pages = []
    for page in document.pages:
        if page.background and tuple(page.background) != (255, 255, 255):
            lowest = min([item.z for item in (*page.pictures, *page.shapes, *page.free)], default=0) - 1
            sheet = Shape("rect", (0.0, 0.0, page.width, page.height), fill=page.background, z=lowest)
            page = replace(page, shapes=[sheet, *page.shapes])
        largest = max(page.width, page.height)
        pages.append(_scaled(page, _LARGEST_PAGE / largest) if largest > _LARGEST_PAGE else page)
    Writer(replace(document, pages=pages)).write(path, on_page)
