"""
What repeats from page to page goes into the Word header or footer: running titles, page
numbers, logos, watermarks and backgrounds. Neighbouring pages with the same content share it.
"""

import hashlib
import re
from dataclasses import dataclass, field, replace
from typing import Dict, List, Optional, Tuple, Union

from python_engine.layout.model import Document, FreeText, Line, Page, Paragraph, Picture, Run, Shape

from .text import PAGE_FIELD

Item = Union[FreeText, Picture, Shape]
_EDGE = 0.15  # share of the page height where a logo or line belongs to the header or footer
_PLACE = 1.5  # points an item may move and still be the same
_NUMBER = re.compile(r"\d+")


@dataclass
class Running:
    """One header or footer and the pages that show it."""
    kind: str  # header or footer
    texts: List[FreeText] = field(default_factory=list)
    items: List[Item] = field(default_factory=list)
    first_number: Optional[int] = None  # printed page number on the first page

    @property
    def empty(self) -> bool:
        return not (self.texts or self.items)


@dataclass
class PagePlan:
    page: Page
    header: Running
    footer: Running
    items: List[Item]  # what stays on the page itself


def _place(box) -> Tuple[int, ...]:
    return tuple(round(v / _PLACE) for v in box)


def _same_box(a, b, tolerance: float) -> bool:
    return all(abs(x - y) <= tolerance for x, y in zip(a, b))


def _look(item: Item) -> Tuple:
    """Everything but the place."""
    if isinstance(item, Picture):
        return "picture", hashlib.sha1(item.data).digest()
    if isinstance(item, Shape):
        return "shape", item.kind, item.stroke, round(item.stroke_width, 1), item.fill, round(item.opacity, 2), item.dash
    runs = tuple((r.text, r.font, r.size, r.bold, r.italic, r.color) for line in item.paragraph.lines for r in line.runs)
    return "text", runs, round(item.angle), item.behind


def _zone(item: Item, page: Page) -> Optional[str]:
    """Header or footer when the item may leave the page body."""
    x0, y0, x1, y1 = item.box
    y0, y1 = min(y0, y1), max(y0, y1)
    if isinstance(item, FreeText):
        return "header" if item.behind else None
    if y1 <= page.height * _EDGE:
        return "header"
    if y0 >= page.height * (1 - _EDGE):
        return "footer"
    covers = abs(x1 - x0) >= page.width * 0.9 and y1 - y0 >= page.height * 0.9
    return "header" if covers else None


def _items(page: Page) -> List[Item]:
    return [*page.pictures, *page.shapes, *page.free]


def _find(item: Item, look: Tuple, page: Page, looks: Dict[int, Tuple]) -> bool:
    return any(looks[id(other)] == look and _same_box(item.box, other.box, _PLACE) for other in _items(page))


def _text_runs(item: FreeText) -> List[Run]:
    marker = item.paragraph.marker or []
    return [*marker, *(run for line in item.paragraph.lines for run in line.runs)]


def _numbers(texts: List[FreeText]) -> List[int]:
    return [int(n) for t in texts for run in _text_runs(t) for n in _NUMBER.findall(run.text) if len(n) < 9]


def _same_but_number(a: List[FreeText], b: List[FreeText], step: int) -> Optional[bool]:
    """
    None when the texts differ, False when they are equal, True when they differ only in
    numbers that went up by step.
    """
    if len(a) != len(b):
        return None
    counted = False
    for one, two in zip(a, b):
        runs_one, runs_two = _text_runs(one), _text_runs(two)
        if len(runs_one) != len(runs_two) or round(one.angle) != round(two.angle) or len(one.paragraph.lines) != len(two.paragraph.lines):
            return None
        tolerance = _PLACE
        for r, s in zip(runs_one, runs_two):
            if replace(r, text="", x=None, spacing=0, scale=1, spacing_only=0) != replace(s, text="", x=None, spacing=0, scale=1, spacing_only=0):
                return None
            if r.text == s.text:
                continue
            if _NUMBER.sub("#", r.text) != _NUMBER.sub("#", s.text):
                return None
            for m, n in zip(_NUMBER.findall(r.text), _NUMBER.findall(s.text)):
                if m != n and int(n) - int(m) != step:
                    return None
            counted, tolerance = True, 8.0
        if not _same_box(one.box, two.box, tolerance):
            return None
    return counted


def _with_field(texts: List[FreeText], other: List[FreeText]) -> Tuple[List[FreeText], Optional[int]]:
    """Puts the page number field where the texts of the next page show another number."""
    number: List[int] = []

    def runs(mine: List[Run], theirs: List[Run]) -> List[Run]:
        out = []
        for r, s in zip(mine, theirs):
            if r.text != s.text:
                counterpart = iter(_NUMBER.findall(s.text))

                def swap(match):
                    if match.group() == next(counterpart):
                        return match.group()
                    number.append(int(match.group()))
                    return PAGE_FIELD

                r = replace(r, text=_NUMBER.sub(swap, r.text))
            out.append(r)
        return out

    out = []
    for one, two in zip(texts, other):
        p, q = one.paragraph, two.paragraph
        lines = [replace(l, runs=runs(l.runs, m.runs)) for l, m in zip(p.lines, q.lines)]
        out.append(replace(one, paragraph=replace(p, lines=lines)))
    return out, number[0] if number else None


def _group(pages: List[Page], kind: str, items: List[List[Item]], looks) -> List[Running]:
    """The header or footer of every page; neighbours that agree get the same object."""
    result: List[Running] = []
    texts = [getattr(page, kind) for page in pages]
    keys = [sorted((_place(i.box), str(looks[id(i)])) for i in own) for own in items]
    start = 0
    while start < len(pages):
        end = start + 1
        counted = False
        size = (round(pages[start].width), round(pages[start].height))
        while end < len(pages) and keys[end] == keys[start] and (round(pages[end].width), round(pages[end].height)) == size:
            same = _same_but_number(texts[start], texts[end], end - start)
            if same is None or (end - start > 1 and same != counted):
                break
            counted = same
            end += 1
        running = Running(kind, texts[start], items[start])
        if counted:
            running.texts, running.first_number = _with_field(texts[start], texts[start + 1])
        result += [running] * (end - start)
        start = end
    return result


def plan_pages(document: Document) -> List[PagePlan]:
    pages = document.pages
    looks = {id(item): _look(item) for page in pages for item in _items(page)}
    moved: Dict[str, List[List[Item]]] = {"header": [], "footer": []}
    for i, page in enumerate(pages):
        neighbours = pages[max(0, i - 1):i] + pages[i + 1:i + 2]
        own: Dict[str, List[Item]] = {"header": [], "footer": []}
        for item in _items(page):
            zone = _zone(item, page)
            if zone and any(_find(item, looks[id(item)], other, looks) for other in neighbours):
                own[zone].append(item)
        for kind in own:
            moved[kind].append(own[kind])
    headers = _group(pages, "header", moved["header"], looks)
    footers = _group(pages, "footer", moved["footer"], looks)
    plans = []
    for i, page in enumerate(pages):
        gone = {id(item) for kind in moved for item in moved[kind][i]}
        plans.append(PagePlan(page, headers[i], footers[i], [item for item in _items(page) if id(item) not in gone]))
    return plans


def running_lines(texts: List[FreeText]) -> Tuple[List[Paragraph], List[FreeText]]:
    """
    Header or footer texts as ordinary paragraphs from top to bottom. Texts beside each other on
    one line are joined with tabs; what cannot be shown so is returned as free text.
    """
    rows: List[List[FreeText]] = []
    free = [t for t in texts if t.angle % 360 or t.behind or not t.paragraph.lines]
    for item in sorted((t for t in texts if not any(t is f for f in free)), key=lambda t: t.box[1]):
        if rows and item.box[1] < max(t.box[3] for t in rows[-1]) - 1.5:
            rows[-1].append(item)
        else:
            rows.append([item])
    paragraphs = []
    for row in rows:
        if len(row) == 1:
            paragraphs.append(row[0].paragraph)
            continue
        row.sort(key=lambda t: t.box[0])
        lines = [t.paragraph.lines[0] for t in row]
        level = all(len(t.paragraph.lines) == 1 and not t.paragraph.marker for t in row)
        if not level or max(l.baseline for l in lines) - min(l.baseline for l in lines) > 1.0:
            free += row
            continue
        runs: List[Run] = list(lines[0].runs)
        for line in lines[1:]:
            left = line.box[0] if line.runs[0].x is None else line.runs[0].x
            runs.append(replace(line.runs[0], text="\t" + line.runs[0].text, x=left))
            runs += line.runs[1:]
        box = (lines[0].box[0], min(l.box[1] for l in lines), lines[-1].box[2], max(l.box[3] for l in lines))
        joined = Line(runs, box, lines[0].baseline)
        paragraphs.append(Paragraph([joined], box, "left", max(t.paragraph.line_height for t in row)))
    return paragraphs, free
