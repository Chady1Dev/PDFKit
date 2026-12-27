"""Writes one page of the model onto a slide."""

import copy
import io
from typing import List, Optional, Tuple
from urllib.parse import urlsplit

from pptx.opc.constants import RELATIONSHIP_TYPE as RT
from pptx.oxml.ns import qn

from python_engine.layout.fonts import text_width
from python_engine.layout.model import Column, FreeText, Page, Paragraph, Picture, Run, Shape, Table

from .table import add_table
from .text import (UNSURE, Placed, add_fill, add_paragraph, compose, emu, is_fixed, left_edge, loose_lines,
                   natural_top, paragraph_rows, place, safe_right, settle_lines, sub)

_PRESETS = {"line": "line", "rect": "rect", "ellipse": "ellipse", "round_rect": "roundRect"}
_LINK_SCHEMES = ("http", "https", "mailto", "tel", "ftp")
_EDGE = 1.5  # points two right edges may differ and still be the same


class TextBox:
    """Paragraphs that share one text box."""

    def __init__(self, paragraph: Paragraph):
        self.top = natural_top(paragraph)
        self.items, self.bottom = compose([paragraph], self.top)

    def add(self, p: Paragraph, obstacles) -> bool:
        """Takes the paragraph when it can stand at its place in this box."""
        item = place(p, self.bottom)
        last = self.items[-1]
        if item.error > 0.3 or item.before > 2.5 * max(last.rows[-1].size, item.rows[0].size):
            return False
        gap = (min(left_edge(p), self.left), self.bottom, max(p.box[2], last.paragraph.box[2]),
               self.bottom + item.before)
        if any(o[0] < gap[2] and o[2] > gap[0] and o[1] < gap[3] and o[3] > gap[1] for o in obstacles):
            return False
        if not self._suits(item):
            return False
        self.items.append(item)
        self.bottom += item.height
        return True

    @property
    def left(self) -> float:
        return min(left_edge(i.paragraph) for i in self.items)

    @staticmethod
    def _right_edge(items: List[Placed]) -> Tuple[float, bool]:
        """Right edge of a box with these paragraphs, and whether it suits all of them."""
        fixed = [i.paragraph.box[2] for i in items if is_fixed(i.paragraph, i.rows)]
        needed = max((safe_right(i.paragraph, i.rows) for i in items if not is_fixed(i.paragraph, i.rows)),
                     default=0.0)
        if fixed:
            return max(fixed), max(fixed) - min(fixed) <= _EDGE and needed <= max(fixed) + _EDGE
        return needed, True

    def _suits(self, item: Placed) -> bool:
        """The paragraph keeps its line breaks in this box, and so do the others."""
        edge, fits = self._right_edge(self.items + [item])
        if not fits:
            return False

        def breaks(items: List[Placed], right: float) -> int:
            return sum(len(loose_lines(i.paragraph, i.rows, right)) for i in items)

        alone = breaks(self.items, self._right_edge(self.items)[0]) + breaks([item], self._right_edge([item])[0])
        return breaks(self.items + [item], edge) <= alone

    def finish(self) -> Tuple[float, float]:
        """Settles the line breaks; returns the left and the right edge."""
        right, left = self._right_edge(self.items)[0], self.left
        for item in self.items:
            settle_lines(item.paragraph, item.rows, right)
            box = item.paragraph.box
            if item.paragraph.align == "center":
                left = min(left, box[0] + box[2] - right)
            elif item.paragraph.align == "right":
                left = min(left, right - (box[2] - box[0]) * (1 + UNSURE))
        return left, right

    @property
    def wraps(self) -> bool:
        return any(len(i.rows) > 1 for i in self.items)


class SlideWriter:

    def __init__(self, slide, page: Page):
        self.slide = slide
        self.page = page
        self.tree = slide.shapes._spTree
        self.next_id = 2
        self.links = {}

    def write(self) -> None:
        page = self.page
        if page.background and tuple(page.background) != (255, 255, 255):
            self._background(page.background)
        tables = [b for band in page.bands for c in band.columns for b in c.blocks if isinstance(b, Table)]
        layers = page.pictures + page.shapes + tables + [f for f in page.free if f.behind]
        for item in self._ordered(layers, tables):
            if isinstance(item, Picture):
                self._picture(item)
            elif isinstance(item, Shape):
                self._shape(item)
            elif isinstance(item, Table):
                add_table(self.tree, item, self._id(), self._link_id)
                self._click_areas([p for cell in item.cells for p in cell.paragraphs])
            else:
                self._free_text(item)
        # Text of the page stands above everything, so that nothing can cover it
        for band in page.bands:
            for column in band.columns:
                self._column(column)
        for item in page.header + page.footer + [f for f in page.free if not f.behind]:
            self._free_text(item)

    @staticmethod
    def _ordered(layers: list, tables: List[Table]) -> list:
        """By z, but nothing that would hide the text of a table comes after it."""
        lines = [(t, line.box) for t in tables for cell in t.cells for p in cell.paragraphs for line in p.lines]

        def level(item):
            if isinstance(item, (Picture, Shape)) and getattr(item, "fill", True) is not None:
                x0, y0, x1, y1 = item.box
                below = [t.z for t, b in lines if t.z <= item.z and x0 < (b[0] + b[2]) / 2 < x1
                         and y0 < (b[1] + b[3]) / 2 < y1]
                if below:
                    return min(below), 0
            return item.z, 1

        return sorted(layers, key=level)

    def _id(self) -> int:
        self.next_id += 1
        return self.next_id - 1

    def _link_id(self, target: str) -> Optional[str]:
        if urlsplit(target).scheme.lower() not in _LINK_SCHEMES:
            return None
        if target not in self.links:
            self.links[target] = self.slide.part.relate_to(target, RT.HYPERLINK, is_external=True)
        return self.links[target]

    def _background(self, color) -> None:
        common = self.slide._element.cSld
        background = sub(common, "p:bg")
        properties = sub(background, "p:bgPr")
        add_fill(properties, color)
        sub(properties, "a:effectLst")
        common.insert(0, background)

    # --- Text

    def _column(self, column: Column) -> None:
        obstacles = [b.box for b in column.blocks if isinstance(b, Table)]
        obstacles += [p.box for p in self.page.pictures]
        boxes, current = [], None
        for block in column.blocks:
            if not isinstance(block, Paragraph):
                current = None
            elif paragraph_rows(block) and not (current and current.add(block, obstacles)):
                current = TextBox(block)
                boxes.append(current)
        for box in boxes:
            left, right = box.finish()
            self._text_box(box.items, (left, box.top, right, box.bottom), box.wraps)

    def _free_text(self, item: FreeText) -> None:
        if not paragraph_rows(item.paragraph):
            return
        box = TextBox(item.paragraph)
        left, right = box.finish()
        top, bottom = box.top, box.bottom
        if item.angle:
            # The shape turns around its centre, which has to be the centre of the text in the PDF
            cx, cy = (item.box[0] + item.box[2]) / 2, (item.box[1] + item.box[3]) / 2
            reach = max(cx - left, right - cx)
            if item.paragraph.align == "left":
                right = 2 * cx - left
            elif item.paragraph.align == "right":
                left = 2 * cx - right
            else:
                left, right = cx - reach, cx + reach
            bottom = 2 * cy - top
        self._text_box(box.items, (left, top, max(right, left + 1), max(bottom, top + 1)), box.wraps, item.angle)

    def _text_box(self, items: List[Placed], box, wraps: bool, angle: float = 0.0) -> None:
        left, top, right, bottom = box
        shape = self._new_shape("Text", box, "rect", text_box=True, angle=angle)
        add_fill(shape.find(qn("p:spPr")), None)
        body = sub(shape, "p:txBody")
        sub(sub(body, "a:bodyPr", wrap="square" if wraps else "none", lIns=0, tIns=0, rIns=0, bIns=0,
                rtlCol=0, anchor="t"), "a:noAutofit")
        sub(body, "a:lstStyle")
        for item in items:
            add_paragraph(body, item, left, right, self._link_id)
        if not angle:
            self._click_areas([i.paragraph for i in items])

    def _click_areas(self, paragraphs: List[Paragraph]) -> None:
        """Links the PDF shows without underline: PowerPoint would underline them as text links."""
        for p in paragraphs:
            for line in p.lines:
                x = line.box[0]
                for run in line.runs:
                    x = run.x if run.x is not None else x
                    text = run.text.lstrip("\t")
                    width = text_width(text, run.font, run.size, run.bold, run.italic, run.spacing_only)
                    target = self._link_id(run.link) if run.link and not run.underline and text.strip() else None
                    if target:
                        area = (x, line.box[1], x + width, line.box[3])
                        shape = self._new_shape("Link", area, "rect", link=target)
                        add_fill(shape.find(qn("p:spPr")), (255, 255, 255), 0.0)
                        sub(sub(shape.find(qn("p:spPr")), "a:ln"), "a:noFill")
                    x += width

    # --- Shapes and pictures

    def _new_shape(self, name: str, box, preset: str, text_box=False, angle=0.0, link=None):
        """A p:sp without theme style, so that no theme shadow or line appears."""
        shape_id = self._id()
        shape = sub(self.tree, "p:sp")
        head = sub(shape, "p:nvSpPr")
        named = sub(head, "p:cNvPr", id=shape_id, name=f"{name} {shape_id}")
        if link:
            sub(named, "a:hlinkClick").set(qn("r:id"), link)
        kind = sub(head, "p:cNvSpPr")
        if text_box:
            kind.set("txBox", "1")
        sub(head, "p:nvPr")
        self._geometry(sub(shape, "p:spPr"), box, preset, angle)
        return shape

    @staticmethod
    def _geometry(properties, box, preset: str, angle: float = 0.0) -> None:
        x0, y0, x1, y1 = box
        xfrm = sub(properties, "a:xfrm")
        if angle:
            xfrm.set("rot", str(int(round(angle % 360 * 60000))))
        if x1 < x0:
            xfrm.set("flipH", "1")
        if y1 < y0:
            xfrm.set("flipV", "1")
        sub(xfrm, "a:off", x=emu(min(x0, x1)), y=emu(min(y0, y1)))
        sub(xfrm, "a:ext", cx=emu(abs(x1 - x0)), cy=emu(abs(y1 - y0)))
        sub(sub(properties, "a:prstGeom", prst=preset), "a:avLst")

    def _shape(self, item: Shape) -> None:
        preset = _PRESETS.get(item.kind, "rect")
        if item.kind == "line":
            shape_id = self._id()
            shape = sub(self.tree, "p:cxnSp")
            head = sub(shape, "p:nvCxnSpPr")
            sub(head, "p:cNvPr", id=shape_id, name=f"Line {shape_id}")
            sub(head, "p:cNvCxnSpPr")
            sub(head, "p:nvPr")
            self._geometry(sub(shape, "p:spPr"), item.box, preset)
        else:
            shape = self._new_shape("Shape", item.box, preset)
            side = min(abs(item.box[2] - item.box[0]), abs(item.box[3] - item.box[1]))
            if item.kind == "round_rect" and item.radius and side:
                corner = int(min(0.5, item.radius / side) * 100000)
                sub(shape.find(".//" + qn("a:avLst")), "a:gd", name="adj", fmla=f"val {corner}")
        properties = shape.find(qn("p:spPr"))
        if item.kind != "line":
            add_fill(properties, item.fill, item.opacity)
        line = sub(properties, "a:ln")
        if item.stroke is None:
            add_fill(line, None)
            return
        line.set("w", str(max(1, emu(item.stroke_width))))
        line.set("cap", "flat")
        add_fill(line, item.stroke, item.opacity)
        sub(line, "a:prstDash", val="dash" if item.dash else "solid")
        sub(line, "a:miter", lim=800000)

    def _picture(self, item: Picture) -> None:
        try:
            _, relation = self.slide.part.get_or_add_image_part(io.BytesIO(item.data))
        except Exception:
            return  # an unreadable picture must not cost the rest of the page
        shape_id = self._id()
        picture = sub(self.tree, "p:pic")
        head = sub(picture, "p:nvPicPr")
        sub(head, "p:cNvPr", id=shape_id, name=f"Picture {shape_id}", descr="")
        sub(sub(head, "p:cNvPicPr"), "a:picLocks", noChangeAspect=1)
        sub(head, "p:nvPr")
        fill = sub(picture, "p:blipFill")
        sub(fill, "a:blip").set(qn("r:embed"), relation)
        sub(sub(fill, "a:stretch"), "a:fillRect")
        self._geometry(sub(picture, "p:spPr"), item.box, "rect")


def moved_page(page: Page, scale: float, dx: float, dy: float) -> Page:
    """The page made larger or smaller and moved, for slides of another size."""
    page = copy.deepcopy(page)

    def box(b):
        return (b[0] * scale + dx, b[1] * scale + dy, b[2] * scale + dx, b[3] * scale + dy)

    def run(r: Run) -> None:
        r.size, r.spacing, r.spacing_only = r.size * scale, r.spacing * scale, r.spacing_only * scale
        r.rise *= scale
        r.x = None if r.x is None else r.x * scale + dx

    def paragraph(p: Paragraph) -> None:
        p.box, p.line_height = box(p.box), p.line_height * scale
        p.first_indent, p.marker_x = p.first_indent * scale, p.marker_x * scale + dx
        for r in p.marker or []:
            run(r)
        for line in p.lines:
            line.box, line.baseline = box(line.box), line.baseline * scale + dy
            for r in line.runs:
                run(r)

    for band in page.bands:
        band.box = box(band.box)
        for column in band.columns:
            column.box = box(column.box)
            for block in column.blocks:
                if isinstance(block, Paragraph):
                    paragraph(block)
                    continue
                block.box = box(block.box)
                block.col_widths = [w * scale for w in block.col_widths]
                block.row_heights = [h * scale for h in block.row_heights]
                for cell in block.cells:
                    cell.borders = tuple((b[0] * scale, b[1]) if b else None for b in cell.borders)
                    for p in cell.paragraphs:
                        paragraph(p)
    for free in page.header + page.footer + page.free:
        free.box = box(free.box)
        paragraph(free.paragraph)
    for item in page.pictures + page.shapes:
        item.box = box(item.box)
    for shape in page.shapes:
        shape.stroke_width *= scale
        shape.radius *= scale
    return page
