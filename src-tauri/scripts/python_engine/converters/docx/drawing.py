"""
Pictures, shapes and text boxes at a fixed place on the page. Text never runs around them.
"""

from typing import Optional, Tuple

from python_engine.layout.model import Picture, Shape

from .package import Part
from .text import hex_color

_PICTURE = "http://schemas.openxmlformats.org/drawingml/2006/picture"
_SHAPE = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
_GEOMETRY = {"line": "line", "rect": "rect", "ellipse": "ellipse", "round_rect": "roundRect"}


def emu(points: float) -> int:
    return round(points * 12700)


class Drawings:
    """Writes the objects of one document; ids are unique and the order follows z."""

    def __init__(self):
        self._count = 0

    def _anchor(self, box: Tuple[float, float, float, float], z: int, behind: bool, name: str, kind: str, inner: str) -> str:
        self._count += 1
        x0, y0, x1, y1 = box
        return (
            f'<wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="{251658240 + z}" '
            f'behindDoc="{int(behind)}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>'
            f'<wp:positionH relativeFrom="page"><wp:posOffset>{emu(x0)}</wp:posOffset></wp:positionH>'
            f'<wp:positionV relativeFrom="page"><wp:posOffset>{emu(y0)}</wp:posOffset></wp:positionV>'
            f'<wp:extent cx="{max(0, emu(x1 - x0))}" cy="{max(0, emu(y1 - y0))}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>'
            f'<wp:wrapNone/><wp:docPr id="{self._count}" name="{name} {self._count}"/><wp:cNvGraphicFramePr/>'
            f'<a:graphic><a:graphicData uri="{kind}">{inner}</a:graphicData></a:graphic></wp:anchor>'
        )

    def picture(self, picture: Picture, part: Part, z: int, behind: bool) -> str:
        x0, y0, x1, y1 = picture.box
        relation = part.image(picture.data, picture.ext)
        inner = (
            '<pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="image"/><pic:cNvPicPr/></pic:nvPicPr>'
            f'<pic:blipFill><a:blip r:embed="{relation}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>'
            f'<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{emu(x1 - x0)}" cy="{emu(y1 - y0)}"/></a:xfrm>'
            '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>'
        )
        return f"<w:drawing>{self._anchor(picture.box, z, behind, 'Picture', _PICTURE, inner)}</w:drawing>"

    def _shape(self, box, z, behind, name, properties, body, text_box=False) -> str:
        inner = f'<wps:wsp><wps:cNvSpPr{" txBox=" + chr(34) + "1" + chr(34) if text_box else ""}/>{properties}{body}</wps:wsp>'
        anchor = self._anchor(box, z, behind, name, _SHAPE, inner)
        return f'<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>{anchor}</w:drawing></mc:Choice></mc:AlternateContent>'

    def shape(self, shape: Shape, z: int, behind: bool) -> str:
        ax, ay, bx, by = shape.box
        box = (min(ax, bx), min(ay, by), max(ax, bx), max(ay, by))
        flip = ""
        if shape.kind == "line":
            flip = (' flipH="1"' if bx < ax else "") + (' flipV="1"' if by < ay else "")
        fill = _fill(shape.fill if shape.kind != "line" else None, shape.opacity)
        if shape.stroke and (shape.stroke_width > 0 or shape.kind == "line"):
            dash = '<a:prstDash val="dash"/>' if shape.dash else ""
            line = f'<a:ln w="{max(1, emu(shape.stroke_width))}">{_fill(shape.stroke, shape.opacity)}{dash}</a:ln>'
        else:
            line = "<a:ln><a:noFill/></a:ln>"
        properties = (
            f'<wps:spPr><a:xfrm{flip}><a:off x="0" y="0"/><a:ext cx="{emu(box[2] - box[0])}" cy="{emu(box[3] - box[1])}"/>'
            f'</a:xfrm><a:prstGeom prst="{_GEOMETRY.get(shape.kind, "rect")}">{_corner(shape, box)}</a:prstGeom>{fill}{line}</wps:spPr>'
        )
        return self._shape(box, z, behind, "Shape", properties, "<wps:bodyPr/>")

    def text_box(self, box, angle: float, content: str, z: int, behind: bool) -> str:
        turn = round((angle % 360) * 60000)
        x0, y0, x1, y1 = box
        properties = (
            f'<wps:spPr><a:xfrm{f" rot={chr(34)}{turn}{chr(34)}" if turn else ""}><a:off x="0" y="0"/>'
            f'<a:ext cx="{emu(x1 - x0)}" cy="{emu(y1 - y0)}"/></a:xfrm>'
            '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr>'
        )
        body = (
            f'<wps:txbx><w:txbxContent>{content}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="square" '
            'lIns="0" tIns="0" rIns="0" bIns="0" anchor="t" anchorCtr="0" upright="0"><a:noAutofit/></wps:bodyPr>'
        )
        return self._shape(box, z, behind, "Text", properties, body, text_box=True)


def _corner(shape: Shape, box) -> str:
    """Corner radius as a share of the shorter side."""
    side = min(box[2] - box[0], box[3] - box[1])
    if shape.kind != "round_rect" or not shape.radius or side <= 0:
        return "<a:avLst/>"
    return f'<a:avLst><a:gd name="adj" fmla="val {round(min(0.5, shape.radius / side) * 100000)}"/></a:avLst>'


def _fill(color: Optional[Tuple[int, int, int]], opacity: float) -> str:
    if color is None:
        return "<a:noFill/>"
    alpha = f'<a:alpha val="{round(opacity * 100000)}"/>' if opacity < 0.995 else ""
    return f'<a:solidFill><a:srgbClr val="{hex_color(color)}">{alpha}</a:srgbClr></a:solidFill>'
