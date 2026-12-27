"""
Word Writer Tests
Hand-made page models are written and the resulting XML is checked; no Office needed.
"""

import io
import os
import sys
import tempfile
import unittest
import zipfile

_curr_dir = os.path.dirname(os.path.abspath(__file__))
_tests_dir = os.path.dirname(_curr_dir)
while _tests_dir in sys.path:
    sys.path.remove(_tests_dir)
_root = os.path.dirname(_tests_dir)
if _root not in sys.path:
    sys.path.insert(0, _root)

import tests  # noqa: F401  (adds src-tauri/scripts to sys.path)

from lxml import etree
from PIL import Image
from python_engine.converters.docx.writer import write_docx
from python_engine.layout.fonts import text_width
from python_engine.layout.model import (
    Band, Cell, Column, Document, FreeText, Line, Page, Paragraph, Picture, Run, Shape, Table,
)

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
WP = "{http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing}"
A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"

# Order of the elements this writer uses, from the schema
ORDER = {
    "pPr": "widowControl tabs spacing ind jc rPr sectPr",
    "rPr": "rFonts b bCs i iCs strike color spacing w position sz szCs u shd vertAlign lang textFill",
    "sectPr": "headerReference footerReference type pgSz pgMar pgNumType cols",
    "tcPr": "tcW gridSpan vMerge tcBorders shd tcMar vAlign",
    "tcBorders": "top left bottom right",
    "tblPr": "tblW tblInd tblLayout tblCellMar",
}


def line(text, x, baseline, size=11.0, right=None, hard=False, **style):
    width = text_width(text.strip(), "Arial", size, style.get("bold", False))
    run = Run(text, "Arial", size, x=x, **style)
    return Line([run], (x, baseline - 0.9 * size, right or x + width, baseline + 0.2 * size), baseline, hard)


def paragraph(lines, right=None, align="left", height=13.0, **more):
    x0 = min(l.box[0] for l in lines)
    box = (x0, lines[0].box[1], right or max(l.box[2] for l in lines), lines[-1].box[3])
    return Paragraph(lines, box, align, height, **more)


def single(text, x, baseline, **style):
    return paragraph([line(text, x, baseline, **style)])


def wrapped(text, x, baseline, width, align="left"):
    """A paragraph broken like a program would do it at this width."""
    lines, current = [], ""
    for word in text.split():
        if current and text_width(current + word, "Arial", 11.0) > width:
            lines.append(line(current, x, baseline + 13 * len(lines)))
            current = ""
        current += word + " "
    lines.append(line(current.strip(), x, baseline + 13 * len(lines)))
    return paragraph(lines, x + width, align)


def free(text, x, baseline, angle=0.0, behind=False, **style):
    p = single(text, x, baseline, **style)
    return FreeText(p, p.box, angle, behind)


def band(*columns):
    boxes = [(c[0].box[0], c[0].box[1], c[-1].box[2], c[-1].box[3]) for c in columns]
    whole = (min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes))
    return Band(whole, [Column(b, list(c)) for b, c in zip(boxes, columns)])


def page(number=1, *bands, **more):
    return Page(number, 612.0, 792.0, bands=list(bands), **more)


def png(color=(200, 0, 0)):
    out = io.BytesIO()
    Image.new("RGB", (8, 8), color).save(out, "PNG")
    return out.getvalue()


LOREM = "Several words that go over more than one line because the column of this text is rather narrow for them"


class WriterCase(unittest.TestCase):

    def write(self, *pages):
        handle, path = tempfile.mkstemp(suffix=".docx")
        os.close(handle)
        self.addCleanup(os.remove, path)
        write_docx(Document(list(pages)), path)
        with zipfile.ZipFile(path) as z:
            self.assertIsNone(z.testzip())
            self.files = {name: z.read(name) for name in z.namelist()}
        parts = {n: etree.fromstring(d) for n, d in self.files.items() if n.endswith((".xml", ".rels"))}
        for name, root in parts.items():
            self.check_order(name, root)
        self.parts = parts
        return parts["word/document.xml"]

    def check_order(self, name, root):
        for element in root.iter():
            if not isinstance(element.tag, str) or not element.tag.startswith(W):
                continue
            wanted = ORDER.get(etree.QName(element).localname)
            if wanted:
                order = wanted.split()
                found = [order.index(etree.QName(child).localname) for child in element]
                self.assertEqual(found, sorted(found), f"{name}: {etree.tostring(element)[:300]}")

    @staticmethod
    def text(element):
        return "".join(element.itertext(W + "t"))

    def baselines(self, body):
        """Baselines of the first lines as Word will place them, for one column of paragraphs."""
        y = int(body.find(f".//{W}pgMar").get(W + "top").lstrip("-"))
        out = {}
        for p in body.find(W + "body").findall(W + "p"):
            spacing = p.find(f"{W}pPr/{W}spacing")
            y += int(spacing.get(W + "before"))
            out[self.text(p)] = (y + 0.8 * int(spacing.get(W + "line"))) / 20
            y += int(spacing.get(W + "line")) + int(spacing.get(W + "after"))
        return out


class TestPagesAndText(WriterCase):

    def test_every_page_is_one_section_with_its_size(self):
        wide = Page(2, 842.0, 595.0, bands=[band([single("two", 72, 100)])])
        root = self.write(page(1, band([single("one", 72, 100)])), wide, page(3))
        sections = root.findall(f".//{W}sectPr")
        self.assertEqual([s.find(W + "type").get(W + "val") for s in sections], ["nextPage"] * 3)
        sizes = [(s.find(W + "pgSz").get(W + "w"), s.find(W + "pgSz").get(W + "orient")) for s in sections]
        self.assertEqual(sizes, [("12240", None), ("16840", "landscape"), ("12240", None)])
        self.assertEqual(root.findall(f".//{W}br"), [])

    def test_oversized_page_is_scaled_to_the_limit_of_word(self):
        root = self.write(Page(1, 3168.0, 1584.0, bands=[band([single("big", 200, 200, size=40.0)])]))
        size = root.find(f".//{W}pgSz")
        self.assertEqual((size.get(W + "w"), size.get(W + "h")), ("31680", "15840"))
        self.assertEqual(root.find(f".//{W}body//{W}r//{W}sz").get(W + "val"), "40")

    def test_lines_land_on_their_baselines(self):
        texts = {"first": 100.0, "second": 131.3, "third": 144.1, "fourth": 400.7}
        root = self.write(page(1, band([single(t, 72, y) for t, y in texts.items()])))
        for text, y in self.baselines(root).items():
            self.assertAlmostEqual(y, texts[text], delta=0.06)

    def test_tight_lines_do_not_push_the_rest_down(self):
        root = self.write(page(1, band([single("a", 72, 100), single("b", 72, 108), single("c", 72, 140)])))
        self.assertAlmostEqual(self.baselines(root)["c"], 140, delta=0.06)

    def test_soft_lines_flow_and_fixed_lines_break(self):
        root = self.write(page(1, band([wrapped(LOREM, 72, 100, 200)])))
        self.assertEqual(root.findall(f".//{W}br"), [])
        self.assertEqual(self.text(root), LOREM)
        poem = paragraph([line("short", 72, 100, hard=True), line("lines", 72, 113)], 300)
        self.assertEqual(len(self.write(page(1, band([poem]))).findall(f".//{W}br")), 1)

    def test_line_ends_stored_in_the_text_are_ignored(self):
        root = self.write(page(1, band([single("one\n two", 72, 100)])))
        self.assertEqual((self.text(root), root.findall(f".//{W}br")), ("one two", []))

    def test_line_that_word_would_fill_differently_gets_a_break(self):
        """The first line leaves room for the next word although it is not marked as fixed."""
        lines = [line("ab ", 72, 100), line("cd is much longer than the line above", 72, 113)]
        self.assertEqual(len(self.write(page(1, band([paragraph(lines)]))).findall(f".//{W}br")), 1)

    def justified(self, width):
        lines = [line("one two three four five six ", 72, 100), line("seven", 72, 113)]
        root = self.write(page(1, band([paragraph(lines, 72 + width, "justify")])))
        spacing = [int(s.get(W + "val")) for s in root.findall(f".//{W}r/{W}rPr/{W}spacing")]
        return len(root.findall(f".//{W}br")), spacing

    def test_justified_text_allows_for_squeezed_spaces(self):
        """Word narrows spaces by a quarter to pull a word up; letter spacing or a break prevents it."""
        full = text_width("one two three four five six seven", "Arial", 11.0)
        self.assertEqual(self.justified(full - 9), (0, []))
        breaks, spacing = self.justified(full - 2)
        self.assertEqual(breaks, 0)
        self.assertGreater(min(spacing), 0)
        self.assertEqual(self.justified(full + 12), (1, []))

    def test_small_differences_in_letter_spacing_are_levelled(self):
        text = wrapped(LOREM, 72, 100, 170)
        for i, l in enumerate(text.lines):
            l.runs[0].spacing = 0.05 * (i % 2)
        root = self.write(page(1, band([text])))
        self.assertEqual(len(root.findall(f".//{W}body//{W}r")), 1)

    def test_run_formatting(self):
        runs = [
            Run("x", "Times New Roman", 10.0, bold=True, italic=True, color=(255, 0, 0), spacing=0.25, scale=0.9),
            Run("2", "Times New Roman", 6.5, superscript=True, rise=3.5),
            Run("n", "Times New Roman", 6.5, subscript=True, rise=-5.0),
            Run("m", "Times New Roman", 10.0, highlight=(255, 255, 0), strike=True, underline=True),
        ]
        root = self.write(page(1, band([paragraph([Line(runs, (72, 90, 100, 102), 100)])])))
        first, power, low, marked = root.findall(f".//{W}r")
        style = first.find(W + "rPr")
        self.assertEqual({style.find(W + "rFonts").get(W + k) for k in ("ascii", "hAnsi", "cs", "eastAsia")}, {"Times New Roman"})
        values = {tag: style.find(W + tag).get(W + "val") for tag in ("color", "spacing", "w", "sz")}
        self.assertEqual(values, {"color": "FF0000", "spacing": "5", "w": "90", "sz": "20"})
        self.assertEqual(power.find(f"{W}rPr/{W}vertAlign").get(W + "val"), "superscript")
        self.assertEqual(low.find(f"{W}rPr/{W}position").get(W + "val"), "-10")
        self.assertEqual(marked.find(f"{W}rPr/{W}shd").get(W + "fill"), "FFFF00")

    def test_equal_runs_become_one(self):
        l = Line([Run("one ", "Arial", 11.0), Run("two", "Arial", 11.0)], (72, 90, 120, 102), 100)
        self.assertEqual(len(self.write(page(1, band([paragraph([l])]))).findall(f".//{W}r")), 1)

    def test_list_item_hangs_on_a_tab(self):
        item = paragraph([line("item", 90, 100)], marker=[Run("1.", "Arial", 11.0, x=72.0)], marker_x=72.0)
        p = self.write(page(1, band([item]))).find(f".//{W}p")
        indent = p.find(f"{W}pPr/{W}ind")
        self.assertEqual((indent.get(W + "left"), indent.get(W + "hanging")), ("360", "360"))
        self.assertEqual(p.find(f"{W}pPr/{W}tabs/{W}tab").get(W + "pos"), "360")
        self.assertEqual(len(p.findall(f"{W}r/{W}tab")), 1)

    def test_gap_in_a_line_becomes_a_tab_stop(self):
        l = Line([Run("Total", "Arial", 11.0, x=72.0), Run("\t42", "Arial", 11.0, x=300.0)], (72, 90, 320, 102), 100)
        p = self.write(page(1, band([paragraph([l])]))).find(f".//{W}p")
        self.assertEqual([t.get(W + "pos") for t in p.iter(W + "tab") if t.get(W + "pos")], ["4560"])

    def test_right_and_centred_text_follow_the_lines_not_the_box(self):
        right = single("12.50", 400, 100)
        right.align, right.box = "right", (72, 90, 500, 102)
        middle = single("title", 300, 140)
        middle.align, middle.box = "center", (72, 130, 500, 142)
        wide = single("a line that sets the margins of the page", 72, 80)
        wide.box = (72, 70, 540, 82)
        root = self.write(page(1, band([wide, right, middle])))
        first, second = root.findall(f".//{W}ind")[-2:]
        edge = 612 - int(root.find(f".//{W}pgMar").get(W + "right")) / 20
        self.assertAlmostEqual(edge - int(first.get(W + "right")) / 20, right.lines[0].box[2], delta=0.1)
        centre = (72 + int(second.get(W + "left")) / 20 + edge - int(second.get(W + "right")) / 20) / 2
        self.assertAlmostEqual(centre, (300 + middle.lines[0].box[2]) / 2, delta=0.1)

    def test_dots_before_a_page_number_become_a_filled_tab(self):
        entry = single("Chapter one ............................ 12", 72, 100)
        form = single("Name: ..............................", 72, 130)
        root = self.write(page(1, band([entry, form])))
        self.assertEqual(self.text(root), "Chapter one12Name: ..............................")
        stop, = root.findall(f".//{W}tabs/{W}tab")
        self.assertEqual((stop.get(W + "val"), stop.get(W + "leader")), ("right", "dot"))
        self.assertEqual(int(stop.get(W + "pos")), round((entry.box[2] - 72) * 20))

    def test_entries_of_a_table_of_contents_stay_apart(self):
        lines = [line(f"Chapter {i} ........................... {i} ", 72, 100 + 13 * i) for i in (1, 2, 3)]
        root = self.write(page(1, band([paragraph(lines)])))
        self.assertEqual([self.text(p) for p in root.iter(W + "p")], ["Chapter 11", "Chapter 22", "Chapter 33"])

    def test_links_that_word_rejects_stay_text(self):
        good = single("good", 72, 100, link="https://example.com/a b?c=1")
        bad = single("bad", 72, 120, link="http://[half")
        script = single("script", 72, 140, link="javascript:alert(1)")
        root = self.write(page(1, band([good, bad, script])))
        self.assertEqual([self.text(h) for h in root.iter(W + "hyperlink")], ["good"])
        targets = [r.get("Target") for r in self.parts["word/_rels/document.xml.rels"] if r.get("TargetMode")]
        self.assertEqual(targets, ["https://example.com/a%20b?c=1"])

    def test_columns_are_word_columns(self):
        title = band([single("title", 72, 80)])
        two = band([wrapped(LOREM, 72, 110, 200)], [wrapped(LOREM, 320, 110, 200)])
        below = band([single("below", 72, 300)])
        root = self.write(page(1, title, two, below))
        sections = root.findall(f".//{W}sectPr")
        self.assertEqual([s.find(W + "type").get(W + "val") for s in sections], ["nextPage", "continuous", "continuous"])
        self.assertEqual(sections[1].find(W + "cols").get(W + "num"), "2")
        self.assertEqual([b.get(W + "type") for b in root.iter(W + "br")], ["column"])
        self.assertEqual(root.findall(f".//{W}txbxContent"), [])


class TestTables(WriterCase):

    def table(self, cells, rows=(20.0, 20.0)):
        return Table((72.0, 100.0, 272.0, 100.0 + sum(rows)), [100.0, 100.0], list(rows), cells)

    def test_merged_cells_borders_and_fill(self):
        borders = ((1.0, (0, 0, 0)),) * 4
        cells = [
            Cell(0, 0, 2, 1, [single("tall", 76, 114, size=9.0)], (200, 220, 255), borders=borders),
            Cell(0, 1, 1, 1, [single("b", 176, 114, size=9.0)], borders=borders),
            Cell(1, 1, 1, 1, [], borders=borders),
        ]
        root = self.write(page(1, band([self.table(cells), single("after", 72, 170)])))
        self.assertEqual([len(r.findall(W + "tc")) for r in root.iter(W + "tr")], [2, 2])
        self.assertEqual([m.get(W + "val") for m in root.iter(W + "vMerge")], ["restart", None])
        self.assertEqual(root.find(f".//{W}tc//{W}shd").get(W + "fill"), "C8DCFF")
        # The line above each row adds to its height: together the table is as high as in the PDF
        heights = [int(h.get(W + "val")) for h in root.iter(W + "trHeight")]
        self.assertEqual(sum(heights) + 3 * 20, 40 * 20 + 20)

    def test_text_never_makes_a_row_grow(self):
        crowded = [single(t, 76, 109 + 9 * i, size=9.0) for i, t in enumerate("ab")]
        for p in crowded:
            p.line_height = 14.0
        root = self.write(page(1, band([self.table([Cell(0, 0, paragraphs=crowded)])])))
        cell = root.find(f".//{W}tc")
        used = sum(int(s.get(W + k)) for s in cell.iter(W + "spacing") if s.get(W + "line") for k in ("before", "after", "line"))
        self.assertLessEqual(used, 400)

    def test_page_that_ends_with_a_table_keeps_its_section(self):
        t = self.table([Cell(0, 0, paragraphs=[single("x", 76, 114)])])
        root = self.write(page(1, band([t])), page(2, band([t])))
        body = root.find(W + "body")
        self.assertEqual([etree.QName(e).localname for e in body], ["tbl", "p", "tbl", "p", "sectPr"])

    def test_two_tables_in_a_row_stay_apart(self):
        low = Table((72.0, 140.0, 272.0, 160.0), [100.0, 100.0], [20.0], [])
        body = self.write(page(1, band([self.table([]), low]))).find(W + "body")
        self.assertEqual([etree.QName(e).localname for e in body][:3], ["tbl", "p", "tbl"])


class TestObjects(WriterCase):

    def anchors(self, root):
        return {a.find(WP + "docPr").get("name").split()[0]: a for a in root.iter(WP + "anchor")}

    def test_picture_sits_at_its_place_and_behind_text(self):
        body = band([single("over the picture", 72, 100)])
        under = Picture((60.0, 80.0, 200.0, 120.0), png(), "png")
        root = self.write(page(1, body, pictures=[under]))
        anchor = self.anchors(root)["Picture"]
        self.assertEqual(anchor.get("behindDoc"), "1")
        self.assertEqual([o.text for o in anchor.iter(WP + "posOffset")], [str(60 * 12700), str(80 * 12700)])
        self.assertIsNotNone(anchor.find(WP + "wrapNone"))
        beside = Picture((300.0, 300.0, 400.0, 400.0), png(), "png")
        root = self.write(page(1, body, pictures=[beside]))
        self.assertEqual(self.anchors(root)["Picture"].get("behindDoc"), "0")

    def test_order_of_objects_follows_the_page(self):
        low = Shape("rect", (60.0, 80.0, 200.0, 120.0), fill=(200, 200, 200), z=1)
        high = Picture((70.0, 85.0, 190.0, 115.0), png(), "png", z=2)
        root = self.write(page(1, band([single("text", 72, 100)]), shapes=[low], pictures=[high]))
        found = self.anchors(root)
        self.assertLess(int(found["Shape"].get("relativeHeight")), int(found["Picture"].get("relativeHeight")))
        self.assertEqual([a.get("behindDoc") for a in found.values()], ["1", "1"])

    def test_page_with_only_a_picture(self):
        root = self.write(page(1, pictures=[Picture((0.0, 0.0, 612.0, 792.0), png(), "png")]))
        self.assertEqual(len(root.findall(f"{W}body/{W}p")), 1)
        self.assertEqual(len(list(root.iter(WP + "anchor"))), 1)

    def test_rising_line_is_flipped(self):
        root = self.write(page(1, shapes=[Shape("line", (100.0, 200.0, 200.0, 100.0), (0, 0, 0), 1.0)]))
        self.assertEqual(root.find(f".//{A}xfrm").get("flipV"), "1")

    def test_corner_radius(self):
        root = self.write(page(1, shapes=[Shape("round_rect", (100.0, 100.0, 300.0, 200.0), fill=(9, 9, 9), radius=10.0)]))
        self.assertEqual(root.find(f".//{A}gd").get("fmla"), "val 10000")

    def test_watermark_is_turned_and_see_through(self):
        mark = free("DRAFT", 200, 400, angle=-45.0, behind=True, size=60.0, opacity=0.3)
        root = self.write(page(1, band([single("text", 72, 100)]), free=[mark]))
        self.assertEqual(root.find(f".//{A}xfrm").get("rot"), str(315 * 60000))
        self.assertEqual(self.anchors(root)["Text"].get("behindDoc"), "1")
        self.assertIn(b"w14:textFill", self.files["word/document.xml"])


class TestHeadersAndFooters(WriterCase):

    def pages(self, count, **more):
        return [
            page(i, band([single("body", 72, 100)]), header=[free("Running title", 72, 40)],
                 footer=[free(f"Page {i + 10} of 99", 280, 770)], **more)
            for i in range(1, count + 1)
        ]

    def test_same_header_is_written_once_with_a_page_field(self):
        root = self.write(*self.pages(3))
        self.assertEqual(sorted(n for n in self.parts if "header" in n or "footer" in n), ["word/footer1.xml", "word/header1.xml"])
        self.assertEqual(len(root.findall(f".//{W}headerReference")), 1)
        footer = self.parts["word/footer1.xml"]
        self.assertEqual([i.text.strip() for i in footer.iter(W + "instrText")], ["PAGE"])
        self.assertEqual(self.text(footer), "Page 1 of 99")
        self.assertEqual(root.find(f".//{W}pgNumType").get(W + "start"), "11")
        self.assertNotIn("Running title", self.text(root))

    def test_other_header_and_no_header(self):
        a, b, c = self.pages(3)
        b.header = [free("Second title", 72, 40)]
        c.header = []
        root = self.write(a, b, c)
        titles = [self.text(self.parts[f"word/header{i}.xml"]) for i in (1, 2, 3)]
        self.assertEqual(titles, ["Running title", "Second title", ""])
        self.assertEqual(len(root.findall(f".//{W}headerReference")), 3)

    def test_header_texts_on_one_line_share_a_paragraph(self):
        one, two = self.pages(2)
        for p in (one, two):
            p.header.append(free("right", 500, 40))
        self.write(one, two)
        header = self.parts["word/header1.xml"]
        self.assertEqual(self.text(header), "Running titleright")
        self.assertEqual(len(header.findall(W + "p")), 1)

    def test_repeated_logo_moves_to_the_footer(self):
        logo = lambda: Picture((250.0, 740.0, 350.0, 780.0), png(), "png")
        root = self.write(*[page(i, band([single("body", 72, 100)]), pictures=[logo()]) for i in (1, 2)])
        self.assertEqual(len(list(root.iter(WP + "anchor"))), 0)
        self.assertEqual(len(list(self.parts["word/footer1.xml"].iter(WP + "anchor"))), 1)
        self.assertEqual(sum(n.startswith("word/media/") for n in self.files), 1)

    def test_repeated_rule_in_the_body_stays_there(self):
        rule = lambda: Shape("line", (300.0, 100.0, 300.0, 700.0), (0, 0, 0), 1.0)
        root = self.write(*[page(i, band([single("body", 72, 100)]), shapes=[rule()]) for i in (1, 2)])
        self.assertEqual(len(list(root.iter(WP + "anchor"))), 2)

    def test_low_header_does_not_push_the_text(self):
        pages = [page(i, band([single("body", 72, 60)]), header=[free("deep", 72, 55)]) for i in (1, 2)]
        root = self.write(*pages)
        self.assertTrue(root.find(f".//{W}pgMar").get(W + "top").startswith("-"))


if __name__ == "__main__":
    unittest.main()
