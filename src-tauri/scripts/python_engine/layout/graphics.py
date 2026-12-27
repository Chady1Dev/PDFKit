"""Pictures, shapes and rendered drawings of a page (R1-R5)."""

import io
import math
from dataclasses import dataclass
from typing import Dict, List, Optional, Sequence, Tuple

import pymupdf
from PIL import Image, ImageChops

from .model import Box, Color, Picture, Shape

LINE_WIDTH = 2.6  # a filled rectangle up to this height is a line
_WHITE = 250


@dataclass
class Drawing:
    kind: str  # line, rect, ellipse, round_rect, complex
    box: Box  # normalised, what is visible of it
    z: int
    stroke: Optional[Color] = None
    stroke_width: float = 0.0
    fill: Optional[Color] = None
    opacity: float = 1.0
    dash: bool = False
    points: Optional[Box] = None  # of a line, with its direction
    radius: float = 0.0
    path: Optional[dict] = None  # as PyMuPDF gives it, when it can be painted again on its own
    white_only: bool = False  # white on white paper: hides text below it, shows nothing itself

    @property
    def horizontal(self) -> bool:
        return self.kind == "line" and self.box[3] - self.box[1] <= LINE_WIDTH + 0.4 \
            and self.box[2] - self.box[0] > self.box[3] - self.box[1]

    @property
    def vertical(self) -> bool:
        return self.kind == "line" and self.box[2] - self.box[0] <= LINE_WIDTH + 0.4 \
            and self.box[3] - self.box[1] > self.box[2] - self.box[0]

    @property
    def color(self) -> Color:
        return self.stroke if self.stroke is not None else self.fill or (0, 0, 0)


def rgb(value: Optional[Sequence[float]]) -> Optional[Color]:
    if value is None:
        return None
    return tuple(min(255, max(0, round(v * 255))) for v in value)


def is_white(color: Optional[Color]) -> bool:
    return color is not None and min(color) >= _WHITE


def area(box: Box) -> float:
    return max(0.0, box[2] - box[0]) * max(0.0, box[3] - box[1])


def meet(a: Box, b: Box) -> Box:
    return max(a[0], b[0]), max(a[1], b[1]), min(a[2], b[2]), min(a[3], b[3])


def join(a: Box, b: Box) -> Box:
    return min(a[0], b[0]), min(a[1], b[1]), max(a[2], b[2]), max(a[3], b[3])


def touches(a: Box, b: Box, gap: float = 0.0) -> bool:
    return (a[0] <= b[2] + gap and b[0] <= a[2] + gap
            and a[1] <= b[3] + gap and b[1] <= a[3] + gap)


def inside(inner: Box, outer: Box, slack: float = 1.0) -> bool:
    return (inner[0] >= outer[0] - slack and inner[1] >= outer[1] - slack
            and inner[2] <= outer[2] + slack and inner[3] <= outer[3] + slack)


Clip = Tuple[Box, bool]  # box, whether it is a plain rectangle


# --- vector drawings ---

def read_drawings(page: pymupdf.Page) -> Tuple[List[Drawing], List[Clip]]:
    """Visible drawings in paint order, and the clip boxes that do not belong to a drawing."""
    result: List[Drawing] = []
    clips: List[Tuple[int, Box, bool]] = []  # level, box, plain rectangle
    free_clips: List[Clip] = []
    page_box = (0.0, 0.0, page.rect.width, page.rect.height)
    pending = None
    for path in page.get_drawings(extended=True):
        level = path.get("level", 0)
        while clips and clips[-1][0] >= level:
            clips.pop()
        if path["type"] == "clip":
            if pending is not None and level <= pending[0]:
                free_clips.append(pending[1:])
            plain = len(path["items"]) == 1 and path["items"][0][0] == "re"
            box = tuple(path["scissor"])
            clips.append((level, box, plain))
            pending = (level, box, plain)
            continue
        if path["type"] == "group":
            continue
        visible = page_box
        for _, box, _ in clips:
            visible = meet(visible, box)
        if pending is not None and level > pending[0]:
            pending = None
        shaped = any(not plain for _, _, plain in clips)
        result.extend(_classify(path, visible, shaped))
    if pending is not None:
        free_clips.append(pending[1:])
    return result, free_clips


def _classify(path: dict, visible: Box, shaped: bool) -> List[Drawing]:
    fill = rgb(path.get("fill")) if "f" in path["type"] else None
    stroke = rgb(path.get("color")) if "s" in path["type"] else None
    fill_opacity = path.get("fill_opacity")
    stroke_opacity = path.get("stroke_opacity")
    opacity = fill_opacity if fill is not None else stroke_opacity
    opacity = 1.0 if opacity is None else round(opacity, 2)
    if fill is not None and fill_opacity == 0:
        fill = None
    if stroke is not None and stroke_opacity == 0:
        stroke = None
    if fill is None and stroke is None:
        return []
    width = (path.get("width") or 0.0) if stroke is not None else 0.0
    if stroke is not None and width < 0.1:
        width = 0.25
    z = path.get("seqno", 0)
    dash = bool(path.get("dashes")) and not str(path["dashes"]).startswith("[] ")
    items = path["items"]

    def make(kind: str, box: Box, points: Optional[Box] = None) -> List[Drawing]:
        grow = 0.0
        if stroke is not None and kind in ("line", "complex"):
            grow = width / 2 if kind == "line" else 0.75 * width  # pointed corners reach further
        seen = meet((box[0] - grow, box[1] - grow, box[2] + grow, box[3] + grow), visible) \
            if grow else meet(box, visible)
        if seen[2] < seen[0] or seen[3] < seen[1] or max(seen[2] - seen[0], seen[3] - seen[1]) < 0.2:
            return []
        cut = area(seen) < 0.97 * area(box) and kind not in ("rect", "line")
        if cut and kind != "complex" and stroke is not None:
            seen = meet((box[0] - width, box[1] - width, box[2] + width, box[3] + width), visible)
        if cut or shaped and kind != "complex" and not inside(box, visible, 0.5):
            kind = "complex"
        whole = not shaped and area(seen) >= 0.97 * area(box)
        return [Drawing(kind, seen, z, stroke, width, fill, opacity, dash, points,
                        path=path if whole else None)]

    def rectangle(box: Box) -> List[Drawing]:
        w, h = box[2] - box[0], box[3] - box[1]
        if stroke is None and min(w, h) <= LINE_WIDTH and max(w, h) > 2.5 * min(w, h):
            seen = meet(box, visible)
            if seen[2] - seen[0] < 0 or seen[3] - seen[1] < 0:
                return []
            middle_x, middle_y = (box[0] + box[2]) / 2, (box[1] + box[3]) / 2
            points = (seen[0], middle_y, seen[2], middle_y) if w >= h else \
                (middle_x, seen[1], middle_x, seen[3])
            return [Drawing("line", seen, z, fill, max(0.25, round(min(w, h), 2)), None, opacity,
                            False, points)]
        if stroke is not None and fill is None and min(w, h) < 0.3:
            return make("line", box, box)
        return make("rect", box)

    kinds = [item[0] for item in items]
    if all(k in ("re", "qu") for k in kinds) and (len(items) == 1 or path.get("even_odd") is not True
                                                  or fill is None):
        boxes = []
        for item in items:
            if item[0] == "qu":
                quad = item[1]
                if not quad.is_rectangular or abs(quad.ul.y - quad.ur.y) > 0.1 \
                        and abs(quad.ul.x - quad.ur.x) > 0.1:
                    boxes = []
                    break
                boxes.append(tuple(quad.rect))
            else:
                boxes.append(tuple(item[1]))
        if boxes:
            return [d for box in boxes for d in rectangle(box)]
    rect = _bounds(items, tuple(path["rect"]))
    if all(k == "l" for k in kinds):
        lines = [(i[1].x, i[1].y, i[2].x, i[2].y) for i in items]
        straight = [abs(a - c) < 0.1 or abs(b - d) < 0.1 for a, b, c, d in lines]
        if fill is not None and 3 <= len(lines) <= 5 and all(straight) and _is_box(lines, rect):
            return rectangle(rect)
        if fill is None and (len(lines) == 1 or all(straight) and len(lines) <= 400):
            if len(lines) in (3, 4) and _is_box(lines, rect) and (len(lines) == 4 or path.get("closePath")):
                return rectangle(rect)
            return [d for a, b, c, e in lines
                    for d in make("line", (min(a, c), min(b, e), max(a, c), max(b, e)), (a, b, c, e))]
        if fill is not None and len(lines) <= 2:
            return []
    w, h = rect[2] - rect[0], rect[3] - rect[1]
    if w > 1 and h > 1 and kinds.count("c") >= 4 and all(k in "cl" for k in kinds) and not shaped:
        if _is_ellipse(items, rect):
            return make("ellipse", rect)
        radius = _corner_radius(items, rect)
        if radius:
            found = make("round_rect", rect)
            for drawing in found:
                drawing.radius = radius
            return found
    return make("complex", rect)


def _bounds(items: list, rect: Box) -> Box:
    """The rectangle of PyMuPDF leaves out points of paths with several parts."""
    points = [p for i in items for p in i[1:] if isinstance(p, pymupdf.Point)]
    for p in points:
        rect = (min(rect[0], p.x), min(rect[1], p.y), max(rect[2], p.x), max(rect[3], p.y))
    return rect


def _is_box(lines: List[Box], rect: Box) -> bool:
    """Lines that run along the four sides of their bounding box."""
    for a, b, c, d in lines:
        vertical = abs(a - c) < 0.1 and (abs(a - rect[0]) < 0.2 or abs(a - rect[2]) < 0.2)
        level = abs(b - d) < 0.1 and (abs(b - rect[1]) < 0.2 or abs(b - rect[3]) < 0.2)
        if not vertical and not level:
            return False
    sides = {(round(a, 1), round(c, 1), round(b, 1), round(d, 1)) for a, b, c, d in lines}
    return len(sides) >= 3 and rect[2] - rect[0] > 0.1 and rect[3] - rect[1] > 0.1


def _is_ellipse(items: list, rect: Box) -> bool:
    if any(i[0] == "l" and abs(i[1] - i[2]) > 0.05 * (rect[2] - rect[0]) for i in items):
        return False
    middle_x, middle_y = (rect[0] + rect[2]) / 2, (rect[1] + rect[3]) / 2
    half_x, half_y = (rect[2] - rect[0]) / 2, (rect[3] - rect[1]) / 2
    slack = 0.05 + 0.15 / min(half_x, half_y)
    points = [p for i in items if i[0] == "c" for p in (i[1], i[4])]
    around = {(p.x > middle_x, p.y > middle_y) for p in points}
    return len(around) >= 3 and all(
        abs(((p.x - middle_x) / half_x) ** 2 + ((p.y - middle_y) / half_y) ** 2 - 1) < 2 * slack
        for p in points)


def _corner_radius(items: list, rect: Box) -> float:
    """Radius of the corners when the path is a rectangle with four round corners, else 0."""
    w, h = rect[2] - rect[0], rect[3] - rect[1]
    longest = [0.0, 0.0]
    for item in items:
        if item[0] != "l":
            continue
        a, b = item[1], item[2]
        if abs(a.y - b.y) < 0.1 and min(abs(a.y - rect[1]), abs(a.y - rect[3])) < 0.2:
            longest[0] = max(longest[0], abs(a.x - b.x))
        elif abs(a.x - b.x) < 0.1 and min(abs(a.x - rect[0]), abs(a.x - rect[2])) < 0.2:
            longest[1] = max(longest[1], abs(a.y - b.y))
        elif abs(a - b) > 0.2:
            return 0.0
    radius = max((w - longest[0]) / 2, (h - longest[1]) / 2)
    if radius <= 0 or radius > 0.5 * min(w, h) + 0.3:
        return 0.0
    corners = set()
    for item in items:
        if item[0] != "c":
            continue
        for point in (item[1], item[4]):
            dx = min(point.x - rect[0], rect[2] - point.x)
            dy = min(point.y - rect[1], rect[3] - point.y)
            if dx > radius + 0.3 or dy > radius + 0.3:
                return 0.0
            if abs(((radius - dx) ** 2 + (radius - dy) ** 2) ** 0.5 - radius) > 0.15 * radius + 0.2:
                return 0.0
            corners.add((point.x > (rect[0] + rect[2]) / 2, point.y > (rect[1] + rect[3]) / 2))
    return round(radius, 2) if len(corners) == 4 else 0.0


def to_shape(drawing: Drawing) -> Shape:
    if drawing.kind == "line":
        points = drawing.points or drawing.box
        width = drawing.stroke_width
        if abs(points[1] - points[3]) < 0.1:
            box = (drawing.box[0], points[1], drawing.box[2], points[1])
        elif abs(points[0] - points[2]) < 0.1:
            box = (points[0], drawing.box[1], points[0], drawing.box[3])
        else:
            box = points
        return Shape("line", box, drawing.color, width, None, drawing.opacity, drawing.dash, drawing.z)
    return Shape(drawing.kind, drawing.box, drawing.stroke, drawing.stroke_width, drawing.fill,
                 drawing.opacity, drawing.dash, drawing.z, drawing.radius)


def cluster(boxes: Sequence[Box], gap: float) -> List[List[int]]:
    """Groups of boxes that touch each other, directly or through others."""
    parent = list(range(len(boxes)))

    def find(i: int) -> int:
        while parent[i] != i:
            parent[i] = parent[parent[i]]
            i = parent[i]
        return i

    order = sorted(range(len(boxes)), key=lambda i: boxes[i][0])
    active: List[int] = []
    for i in order:
        active = [j for j in active if boxes[j][2] + gap >= boxes[i][0]]
        for j in active:
            if boxes[j][1] <= boxes[i][3] + gap and boxes[i][1] <= boxes[j][3] + gap:
                parent[find(i)] = find(j)
        active.append(i)
    groups: Dict[int, List[int]] = {}
    for i in range(len(boxes)):
        groups.setdefault(find(i), []).append(i)
    return list(groups.values())


def read_shadings(page: pymupdf.Page) -> List[Drawing]:
    """Colour gradients, which are not in the list of drawings."""
    page_box = (0.0, 0.0, page.rect.width, page.rect.height)
    result = []
    for number, (kind, box, *_) in enumerate(page.get_bboxlog()):
        if kind == "fill-shade":
            seen = meet(tuple(box), page_box)
            if area(seen) > 1:
                result.append(Drawing("complex", seen, number, fill=(128, 128, 128)))
    return result


def line_families(drawings: Sequence[Drawing]) -> List[Box]:
    """Areas of three or more equal, evenly spaced level lines: the grid of a chart."""
    groups: Dict[Tuple[int, int], List[Drawing]] = {}
    for d in drawings:
        if d.horizontal and d.box[2] - d.box[0] > 40:
            groups.setdefault((round(d.box[0] / 2), round(d.box[2] / 2)), []).append(d)
    result = []
    for members in groups.values():
        ys = sorted(d.box[1] for d in members)
        start = 0
        while start + 2 < len(ys):
            step = ys[start + 1] - ys[start]
            end = start + 1
            while end + 1 < len(ys) and abs(ys[end + 1] - ys[end] - step) < 0.1 * step:
                end += 1
            if end - start >= 2 and step > 6:
                result.append((members[0].box[0], ys[start], members[0].box[2], ys[end]))
            start = end
    return result


@dataclass
class Figure:
    """Drawings that become one picture."""
    box: Box
    z: int
    paths: Optional[List[dict]]  # None when only the page itself can show it
    faint: bool = False  # a light, large mark behind the text


def find_figures(drawings: List[Drawing], page_area: float) -> Tuple[List[Figure], List[Drawing]]:
    """Drawings to render as pictures, and the simple shapes that stay editable."""
    simple = [d for d in drawings if d.kind != "complex"]
    faint = [d for d in drawings if d.kind == "complex" and d.path is not None and _is_faint(d)]
    marks = [_figure([faint[i] for i in group]) for group in cluster([d.box for d in faint], 6.0)]
    marks = [m for m in marks if area(m.box) > 0.08 * page_area]
    inside_marks = {id(d) for d in faint if any(inside(d.box, m.box) for m in marks)}
    for mark in marks:
        mark.faint = True
    parts = [d for d in drawings if d.kind == "complex" and id(d) not in inside_marks]
    figures = [_figure([parts[i] for i in group]) for group in cluster([d.box for d in parts], 2.0)]
    # charts and maps made of very many simple shapes
    rest = []
    for group in cluster([d.box for d in simple], 1.5):
        members = [simple[i] for i in group]
        if len(members) > 60:
            figures.append(_figure(members))
        else:
            rest += members
    # what is taken from the page shows everything there, so nothing else may be painted again
    changed = True
    while changed and any(f.paths is None for f in figures):
        changed = False
        for figure in list(figures):
            if figure.paths is not None:
                continue
            keep = []
            for d in rest:
                shared = area(meet(_thick(d.box), figure.box))
                if shared > 0.5 * area(_thick(d.box)):
                    figure.box, figure.z = join(figure.box, _thick(d.box)), max(figure.z, d.z)
                    changed = True
                else:
                    keep.append(d)
            rest = keep
            for other in figures:
                if other is not figure and touches(other.box, figure.box, -0.5):
                    figure.box, figure.z = join(figure.box, other.box), max(figure.z, other.z)
                    figures.remove(other)
                    changed = True
                    break
            if changed:
                break
    rest = [d for d in rest if not d.white_only]
    rest.sort(key=lambda d: d.z)
    return marks + figures, rest


def _is_faint(d: Drawing) -> bool:
    color = d.fill or d.stroke or (0, 0, 0)
    seen = [255 - (255 - c) * d.opacity for c in color]
    return min(seen) > 150 and max(seen) - min(seen) < 60


def _figure(members: List[Drawing]) -> Figure:
    box = members[0].box
    for d in members[1:]:
        box = join(box, d.box)
    paths: Optional[List[dict]] = []
    for d in members:
        if d.path is None:
            paths = None
            break
        paths.append(d.path)
    if paths and sum(len(p["items"]) for p in paths) > 15000:
        paths = None
    return Figure(_thick(box), max(d.z for d in members), paths)


def _thick(box: Box) -> Box:
    return box[0] - 0.1, box[1] - 0.1, box[2] + 0.1, box[3] + 0.1


# --- rendering ---

class Painter:
    """Renders parts of one page; the text is removed first where it would be seen."""

    def __init__(self, page: pymupdf.Page, text_boxes: Sequence[Box]) -> None:
        self.page = page
        self.text_boxes = text_boxes
        self.paper: Color = (255, 255, 255)
        self._bare_document = None
        self._bare: Optional[pymupdf.Page] = None

    def _without_text(self) -> pymupdf.Page:
        if self._bare is None:
            document = pymupdf.open()
            document.insert_pdf(self.page.parent, from_page=self.page.number,
                                to_page=self.page.number, links=False, annots=False)
            bare = document[0]
            bare.add_redact_annot(bare.rect, fill=False)
            bare.apply_redactions(images=0, graphics=0, text=0)
            self._bare_document, self._bare = document, bare
        return self._bare

    def pixmap(self, box: Box, zoom: float, alpha: bool = True, text: bool = False) -> pymupdf.Pixmap:
        page = self.page
        if not text and any(touches(box, t, -0.2) for t in self.text_boxes):
            page = self._without_text()
        return page.get_pixmap(matrix=pymupdf.Matrix(zoom, zoom), clip=pymupdf.Rect(box), alpha=alpha)

    def image(self, box: Box, zoom: float, text: bool = False) -> Optional[Image.Image]:
        pixmap = self.pixmap(box, zoom, True, text)
        if not pixmap.width or not pixmap.height:
            return None
        image = Image.frombytes("RGBa", (pixmap.width, pixmap.height), pixmap.samples).convert("RGBA")
        # programs that shrink the picture mix in the colour of transparent pixels: not black
        alpha = image.getchannel("A")
        paper = Image.new("RGBA", image.size, (*self.paper, 0))
        return Image.composite(image, paper, alpha.point(lambda a: 255 if a else 0))


def paint_figure(painter: Painter, figure: Figure) -> Optional[Picture]:
    """The picture of a figure. Its own paths are painted on an empty page, so that no other layer is in it."""
    if figure.paths is None:
        return render(painter, figure.box, figure.z, True)
    document = pymupdf.open()
    page = document.new_page(width=painter.page.rect.width, height=painter.page.rect.height)
    shape = page.new_shape()
    for path in figure.paths:
        for item in path["items"]:
            if item[0] == "l":
                shape.draw_line(item[1], item[2])
            elif item[0] == "c":
                shape.draw_bezier(*item[1:5])
            elif item[0] == "re":
                shape.draw_rect(item[1])
            elif item[0] == "qu":
                shape.draw_quad(item[1])
        caps = path.get("lineCap") or 0
        shape.finish(
            fill=path.get("fill"), color=path.get("color"), dashes=path.get("dashes"),
            even_odd=bool(path.get("even_odd")), closePath=bool(path.get("closePath")),
            lineJoin=int(path.get("lineJoin") or 0), lineCap=max(caps) if isinstance(caps, tuple) else int(caps),
            width=path.get("width") or (1 if path.get("fill") is None else 0),
            stroke_opacity=1 if path.get("stroke_opacity") is None else path["stroke_opacity"],
            fill_opacity=1 if path.get("fill_opacity") is None else path["fill_opacity"])
    shape.commit()
    own = Painter(page, [])
    own.paper = painter.paper
    return render(own, figure.box, figure.z, True)


def encode(image: Image.Image, photo: bool = False) -> Tuple[bytes, str]:
    buffer = io.BytesIO()
    if image.mode == "RGBA" and image.getextrema()[3][0] == 255:
        image = image.convert("RGB")
    if photo and image.mode == "RGB":
        image.save(buffer, "JPEG", quality=92)
        return buffer.getvalue(), "jpg"
    image.save(buffer, "PNG")
    return buffer.getvalue(), "png"


def zoom_for(box: Box, dpi: float = 300.0, most: float = 6e6) -> float:
    zoom = dpi / 72
    pixels = area(box) * zoom * zoom
    if pixels > most:
        zoom *= (most / pixels) ** 0.5
    return zoom


def _whole_pixels(box: Box, zoom: float) -> Box:
    """So that a picture is not moved or stretched by a fraction of a pixel."""
    return (math.floor(box[0] * zoom + 0.01) / zoom, math.floor(box[1] * zoom + 0.01) / zoom,
            math.ceil(box[2] * zoom - 0.01) / zoom, math.ceil(box[3] * zoom - 0.01) / zoom)


def render(painter: Painter, box: Box, z: int, drawing: bool, text: bool = False,
           dpi: float = 300.0) -> Optional[Picture]:
    page = painter.page.rect
    box = meet(box, (0.0, 0.0, page.width, page.height))
    zoom = zoom_for(box, dpi)
    box = _whole_pixels(box, zoom)
    image = painter.image(box, zoom, text)
    if image is None or image.getextrema()[3][1] == 0:
        return None
    data, ext = encode(image)
    return Picture(box, data, ext, z, drawing)


# --- pictures ---

class PictureStore:
    """Original picture bytes per xref; the same bytes serve every page."""

    def __init__(self, document: pymupdf.Document) -> None:
        self.document = document
        self.originals: Dict[int, Optional[Tuple[bytes, str]]] = {}
        self.finished: Dict[tuple, Tuple[bytes, str, Box]] = {}

    def original(self, xref: int) -> Optional[Tuple[bytes, str]]:
        if xref not in self.originals:
            self.originals[xref] = self._load(xref)
        return self.originals[xref]

    def _load(self, xref: int) -> Optional[Tuple[bytes, str]]:
        try:
            raw = self.document.extract_image(xref)
        except Exception:
            return None
        if not raw or raw.get("smask"):
            return None
        data, ext = raw["image"], raw["ext"]
        try:
            with Image.open(io.BytesIO(data)) as image:
                if ext in ("jpeg", "jpg") and image.mode in ("RGB", "L"):
                    return data, "jpg"
                if ext == "png" and image.mode in ("RGB", "L", "P", "1"):
                    return data, "png"
                if image.mode in ("RGB", "L", "P", "1"):
                    buffer = io.BytesIO()
                    image.save(buffer, "PNG")
                    return buffer.getvalue(), "png"
        except Exception:
            return None
        return None


def read_pictures(page: pymupdf.Page, painter: Painter, store: PictureStore,
                  free_clips: List[Clip], drawings: List[Drawing]) -> List[Picture]:
    infos = page.get_image_info(xrefs=True)
    if not infos:
        return []
    page_box = (0.0, 0.0, page.rect.width, page.rect.height)
    orders = [(n, entry[1]) for n, entry in enumerate(page.get_bboxlog())
              if entry[0] in ("fill-image", "fill-imgmask")]
    images = []
    for info in infos:
        box = tuple(info["bbox"])
        z = 0
        for number, (order, other) in enumerate(orders):
            if max(abs(a - b) for a, b in zip(box, other)) < 1.5:
                z = order
                del orders[number]
                break
        seen = meet(box, page_box)
        if seen[2] - seen[0] < 0.5 or seen[3] - seen[1] < 0.5:
            continue
        images.append((info, box, seen, z))

    result = []
    # strips and tiles of one picture belong together
    for group in cluster([i[2] for i in images], 0.6):
        members = [images[i] for i in group]
        if len(members) > 1 and _is_tiled(members):
            whole = members[0][2]
            for member in members[1:]:
                whole = join(whole, member[2])
            picture = render(painter, whole, max(m[3] for m in members), False,
                             dpi=min(300.0, max(_native_dpi(m[0], m[1]) for m in members) or 150.0))
            if picture:
                result.append(picture)
            continue
        for member in members:
            picture = _picture(page, painter, store, free_clips, drawings, *member)
            if picture:
                result.append(picture)
    result.sort(key=lambda p: p.z)
    return result


def _is_tiled(members: list) -> bool:
    boxes = [m[2] for m in members]
    total = sum(area(b) for b in boxes)
    whole = boxes[0]
    for box in boxes[1:]:
        whole = join(whole, box)
    return 0.97 * area(whole) < total < 1.05 * area(whole)


def _native_dpi(info: dict, box: Box) -> float:
    width = max(1.0, box[2] - box[0])
    return info["width"] / width * 72


def _picture(page: pymupdf.Page, painter: Painter, store: PictureStore, free_clips: List[Clip],
             drawings: List[Drawing], info: dict, box: Box, seen: Box, z: int) -> Optional[Picture]:
    xref = info.get("xref", 0)
    above = any(d.z > z and touches(d.box, box, -0.5) for d in drawings)
    near = [(c, plain) for c, plain in free_clips if touches(c, box, -0.5) and inside(c, box, 2.0)]
    clips = [c for c, _ in near if not inside(box, c, 0.7) and area(c) > 0.02 * area(box)]
    shaped = any(not plain and area(c) > 0.5 * area(box) for c, plain in near)
    key = (xref, round(box[2] - box[0], 1), round(box[3] - box[1], 1),
           tuple(round(v, 3) for v in info["transform"][:4]))
    simple = xref and not above and not clips and not shaped and seen == box
    if simple and key in store.finished:
        data, ext, moved = store.finished[key]
        return Picture((box[0] + moved[0], box[1] + moved[1], box[2] + moved[2], box[3] + moved[3]),
                       data, ext, z)
    a, b, c, d = info["transform"][:4]
    upright = a > 0 and d > 0 and abs(b) < 0.01 * a and abs(c) < 0.01 * d
    original = store.original(xref) if xref and upright and not info.get("has-mask") else None
    picture = None
    if original is not None:
        small = _small(original[0])
        for clip in sorted(clips, key=area, reverse=True):
            if small is None or _is_cut(small, painter, box, clip):
                seen = meet(seen, clip)
                break
        if seen == box and not shaped and (small is None or _match(small, painter, box, box) > 0.93):
            picture = Picture(box, original[0], original[1], z)
    elif clips:
        clip = max(clips, key=area)
        if _is_empty_around(painter, seen, clip):
            seen = meet(seen, clip)
    if picture is None:
        dpi = min(400.0, max(150.0, _native_dpi(info, box)))
        zoom = zoom_for(seen, dpi, 1.2e7)
        seen = _whole_pixels(seen, zoom)
        image = painter.image(seen, zoom)
        if image is None or image.getextrema()[3][1] == 0:
            return None
        photo = bool(original) and original[1] == "jpg"
        data, ext = encode(image, photo)
        picture = Picture(seen, data, ext, z)
    if simple:
        store.finished[key] = (picture.data, picture.ext,
                               tuple(p - q for p, q in zip(picture.box, box)))
    return picture


def _small(data: bytes) -> Optional[Image.Image]:
    try:
        with Image.open(io.BytesIO(data)) as image:
            image.draft("RGB", (400, 400))
            image = image.convert("RGB")
            image.thumbnail((400, 400), Image.Resampling.BOX)
            return image
    except Exception:
        return None


def _match(small: Image.Image, painter: Painter, box: Box, part: Box) -> float:
    """How much of the page at this place looks like the picture there, 0 to 1."""
    zoom = min(8.0, max(64.0 / max(part[2] - part[0], part[3] - part[1]),
                        5.0 / max(0.5, min(part[2] - part[0], part[3] - part[1]))))
    pixmap = painter.pixmap(part, zoom, False)
    if pixmap.width < 2 or pixmap.height < 2:
        return 1.0
    page = Image.frombytes("RGB", (pixmap.width, pixmap.height), pixmap.samples)
    scale_x, scale_y = small.width / (box[2] - box[0]), small.height / (box[3] - box[1])
    source = ((part[0] - box[0]) * scale_x, (part[1] - box[1]) * scale_y,
              (part[2] - box[0]) * scale_x, (part[3] - box[1]) * scale_y)
    own = small.resize(page.size, Image.Resampling.BILINEAR, box=meet(source, (0, 0, *small.size)))
    difference = ImageChops.difference(own, page).convert("L").histogram()
    return sum(difference[:45]) / max(1, sum(difference))


def _is_empty_around(painter: Painter, box: Box, clip: Box) -> bool:
    """Whether the page shows nothing in the part of the box outside of the clip."""
    image = painter.image(box, min(1.0, 200 / max(box[2] - box[0], box[3] - box[1], 1.0)))
    if image is None:
        return True
    alpha = image.getchannel("A")
    x, y = image.width / (box[2] - box[0]), image.height / (box[3] - box[1])
    hole = (int((clip[0] - box[0]) * x), int((clip[1] - box[1]) * y),
            int((clip[2] - box[0]) * x) + 1, int((clip[3] - box[1]) * y) + 1)
    alpha.paste(0, hole)
    shown = sum(alpha.histogram()[16:])
    return shown < 0.05 * image.width * image.height


def _is_cut(small: Image.Image, painter: Painter, box: Box, clip: Box) -> bool:
    """Whether the picture is missing outside of the clip."""
    strips = [(box[0], box[1], clip[0], box[3]), (clip[2], box[1], box[2], box[3]),
              (box[0], box[1], box[2], clip[1]), (box[0], clip[3], box[2], box[3])]
    page = (0.0, 0.0, painter.page.rect.width, painter.page.rect.height)
    strips = [s for s in (meet(s, page) for s in strips) if s[2] - s[0] > 0.6 and s[3] - s[1] > 0.6]
    if not strips:
        return True
    return _match(small, painter, box, max(strips, key=area)) < 0.6
