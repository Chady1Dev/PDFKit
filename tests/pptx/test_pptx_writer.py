"""
PPTX Writer Tests
Builds page models by hand and checks the structure of the slides written from them.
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

from PIL import Image
from pptx import Presentation
from pptx.oxml.ns import qn
from python_engine.converters.pptx.engine import slide_size, write_presentation
from python_engine.converters.pptx.text import first_baseline
from python_engine.layout.fonts import text_width
from python_engine.layout.model import (
    Band, Cell, Column, Document, FreeText, Line, Page, Paragraph, Picture, Run, Shape, Table,
)

EMU = 12700
BLACK = (0, 0, 0)


def paragraph(x, baseline, texts, size=10, pitch=12.0, right=None, hard=False, **options):
    lines = []
    for i, text in enumerate(texts):
        y = baseline + i * pitch
        width = text_width(text.rstrip(), "Arial", size)
        lines.append(Line([Run(text, "Arial", size, x=x)], (x, y - size, x + width, y + 2), y, hard))
    right = right or max(line.box[2] for line in lines)
    return Paragraph(lines, (x, lines[0].box[1], right, lines[-1].box[3]), line_height=pitch, **options)


def page(blocks=(), width=595.0, height=842.0, **options):
    box = (0, 0, width, height)
    return Page(1, width, height, [Band(box, [Column(box, list(blocks))])], **options)


def png(size=(8, 8)):
    data = io.BytesIO()
    Image.new("RGBA", size, (255, 0, 0, 128)).save(data, "PNG")
    return data.getvalue()


class TestPptxWriter(unittest.TestCase):

    def write(self, *pages, title=""):
        handle, path = tempfile.mkstemp(suffix=".pptx")
        os.close(handle)
        self.addCleanup(os.remove, path)
        write_presentation(Document(list(pages), title), path)
        self.path = path
        return Presentation(path)

    def boxes(self, slide):
        return [s for s in slide.shapes if s.has_text_frame and s.text_frame.text]

    def test_paragraphs_of_a_column_share_one_box(self):
        prs = self.write(page([paragraph(50, 60, ["First paragraph"]), paragraph(50, 80, ["Second one"])]))
        boxes = self.boxes(prs.slides[0])
        self.assertEqual(len(boxes), 1)
        self.assertEqual([p.text for p in boxes[0].text_frame.paragraphs], ["First paragraph", "Second one"])

    def test_large_gap_and_table_start_a_new_box(self):
        table = Table((50, 100, 150, 120), [100], [20], [Cell(0, 0)])
        prs = self.write(page([paragraph(50, 60, ["One"]), paragraph(50, 72, ["Two"]), table,
                               paragraph(50, 135, ["Three"]), paragraph(50, 400, ["Four"])]))
        self.assertEqual([b.text_frame.text for b in self.boxes(prs.slides[0])], ["One\nTwo", "Three", "Four"])

    def test_first_baseline_and_line_spacing(self):
        prs = self.write(page([paragraph(50, 100, ["one two", "three four", "five"], pitch=13.2)]))
        box = self.boxes(prs.slides[0])[0]
        spacing = int(box._element.find(".//" + qn("a:lnSpc"))[0].get("val")) / 100000
        self.assertEqual(spacing, 1.10)
        self.assertAlmostEqual(box.top / EMU + first_baseline("Arial", spacing) * 10, 100, delta=0.05)

    def test_box_has_no_insets_and_no_autofit(self):
        prs = self.write(page([paragraph(50, 60, ["Text"])]))
        body = self.boxes(prs.slides[0])[0]._element.find(".//" + qn("a:bodyPr"))
        self.assertEqual([body.get(k) for k in ("lIns", "tIns", "rIns", "bIns")], ["0"] * 4)
        self.assertEqual([c.tag for c in body], [qn("a:noAutofit")])

    def test_only_hard_breaks_are_written(self):
        soft = paragraph(50, 60, ["alpha beta ", "gamma delta"])
        hard = paragraph(50, 200, ["alpha beta ", "gamma delta"], hard=True)
        prs = self.write(page([soft, hard]))
        first, second = self.boxes(prs.slides[0])
        self.assertEqual(first.text_frame.text, "alpha beta gamma delta")
        self.assertEqual(second.text_frame.text, "alpha beta\vgamma delta")

    def test_soft_lines_cannot_take_the_next_word(self):
        prs = self.write(page([paragraph(50, 60, ["alpha beta gamma ", "delta epsilon"], right=300)]))
        box = self.boxes(prs.slides[0])[0]
        self.assertLess(box.width / EMU, text_width("alpha beta gamma delta", "Arial", 10))
        self.assertGreaterEqual(box.width / EMU, text_width("alpha beta gamma", "Arial", 10))

    def test_hanging_first_line_breaks_at_its_place(self):
        # The first line starts 30 pt further left; the wide paragraph above makes the box wide
        text = paragraph(80, 80, ["alpha beta gamma ", "delta epsilon"], first_indent=-30.0)
        wide = paragraph(50, 60, ["alpha beta gamma delta epsilon zeta eta theta"])
        prs = self.write(page([wide, text]))
        texts = [p.text for b in self.boxes(prs.slides[0]) for p in b.text_frame.paragraphs]
        box = self.boxes(prs.slides[0])[-1]
        room = box.width / EMU
        self.assertTrue("\v" in texts[-1] or room < text_width("alpha beta gamma delta", "Arial", 10) * 1.01)

    def test_justified_text_that_runs_on_is_stretched_to_the_end(self):
        texts = ["alpha beta gamma ", "delta epsilon zeta"]
        full, ended = paragraph(50, 60, texts, right=160, align="justify"), paragraph(50, 160, texts, right=160, align="justify")
        x0, y0, _, y1 = full.lines[1].box
        full.lines[1].box = (x0, y0, 160, y1)
        first, second = self.boxes(self.write(page([full, ended])).slides[0])
        self.assertEqual(first._element.find(".//" + qn("a:endParaRPr")).get("sz"), "100")
        self.assertTrue(first.text_frame.text.endswith("\v"))
        self.assertFalse(second.text_frame.text.endswith("\v"))

    def test_bullets_and_numbers_hang(self):
        items = [paragraph(70, 60, ["point"], marker=[Run("•", "Arial", 10)], marker_x=52),
                 paragraph(70, 74, ["number"], marker=[Run("3.", "Arial", 10)], marker_x=52)]
        prs = self.write(page(items))
        bullet, number = self.boxes(prs.slides[0])[0].text_frame.paragraphs
        self.assertEqual(bullet._p.pPr.find(qn("a:buChar")).get("char"), "•")
        self.assertEqual(bullet.text, "point")
        self.assertEqual(number.text, "3.\tnumber")
        for p in (bullet, number):
            self.assertEqual((p._p.pPr.get("marL"), p._p.pPr.get("indent")), (str(18 * EMU), str(-18 * EMU)))

    def test_text_after_a_tab_gets_a_tab_stop(self):
        p = paragraph(50, 60, ["Label"])
        p.lines[0].runs.append(Run("\tvalue", "Arial", 10, x=200))
        prs = self.write(page([p]))
        stop = self.boxes(prs.slides[0])[0]._element.find(".//" + qn("a:tab"))
        self.assertEqual(int(stop.get("pos")), 150 * EMU)

    def test_run_style(self):
        p = paragraph(50, 60, ["x"])
        p.lines[0].runs = [Run("a", "Times New Roman", 9.5, bold=True, italic=True, spacing_only=-0.12, color=(1, 2, 3)),
                           Run("2", "Times New Roman", 6, superscript=True, rise=3.0)]
        prs = self.write(page([p]))
        styled, raised = self.boxes(prs.slides[0])[0].text_frame.paragraphs[0].runs
        self.assertEqual((styled.font.name, styled.font.size.pt, styled.font.bold, styled.font.italic),
                         ("Times New Roman", 9.5, True, True))
        self.assertEqual(styled._r.rPr.get("spc"), "-12")
        self.assertEqual(raised._r.rPr.get("sz"), "900")
        self.assertEqual(raised._r.rPr.get("baseline"), "33333")

    def test_table_geometry_merge_and_borders(self):
        line = (0.5, BLACK)
        cells = [Cell(0, 0, col_span=2, paragraphs=[paragraph(55, 113, ["Head"])], fill=(1, 2, 3), borders=(line,) * 4),
                 Cell(1, 0, borders=(None, line, line, None)), Cell(1, 1, paragraphs=[paragraph(155, 128, ["cell"])])]
        prs = self.write(page([Table((50, 100, 250, 132), [100, 100], [20, 12], cells)]))
        frame = next(s for s in prs.slides[0].shapes if s.has_table)
        table = frame.table
        self.assertEqual((frame.left, frame.top), (50 * EMU, 100 * EMU))
        self.assertEqual([r.height for r in table.rows], [20 * EMU, 12 * EMU])
        self.assertEqual([c.width for c in table.columns], [100 * EMU] * 2)
        self.assertTrue(table.cell(0, 0).is_merge_origin and table.cell(0, 1).is_spanned)
        self.assertEqual(table.cell(0, 0).text, "Head")
        # The neighbour of a border repeats it, an edge without one is explicitly empty
        neighbour = table.cell(1, 1)._tc.tcPr
        self.assertIsNotNone(neighbour.find(qn("a:lnL")).find(qn("a:solidFill")))
        self.assertIsNotNone(neighbour.find(qn("a:lnR")).find(qn("a:noFill")))

    def test_merged_cell_keeps_its_outer_borders(self):
        line = (1.0, BLACK)
        cells = [Cell(0, 0, 2, 2, borders=(line,) * 4)] + [Cell(r, 2) for r in range(3)] + [Cell(2, 0), Cell(2, 1)]
        prs = self.write(page([Table((50, 100, 200, 160), [50] * 3, [20] * 3, cells)]))
        first = next(s for s in prs.slides[0].shapes if s.has_table).table.cell(0, 0)._tc.tcPr
        for side in ("a:lnL", "a:lnR", "a:lnT", "a:lnB"):
            self.assertIsNotNone(first.find(qn(side)).find(qn("a:solidFill")), side)

    def test_margins_of_a_merged_cell_fit_its_first_grid_cell(self):
        # PowerPoint makes the first column wider or the first row higher otherwise
        for align, x in (("left", 180), ("center", 150), ("right", 60)):
            text = paragraph(x, 145, ["text"], align=align)
            cells = [Cell(0, 0, 3, 4, paragraphs=[text])]
            prs = self.write(page([Table((50, 100, 250, 160), [50] * 4, [20] * 3, cells)]))
            tc = next(s for s in prs.slides[0].shapes if s.has_table).table.cell(0, 0)._tc
            margin = {k: int(tc.tcPr.get(k)) / EMU for k in ("marL", "marR", "marT", "marB")}
            self.assertLessEqual(margin["marL"] + margin["marR"], 48, align)
            self.assertLessEqual(margin["marT"] + margin["marB"], 18, align)
            props = tc.txBody.find(qn("a:p")).pPr
            if props.get("algn") == "l":
                self.assertAlmostEqual(50 + margin["marL"] + int(props.get("marL")) / EMU, x, delta=0.1)

    def test_filled_shape_does_not_hide_table_text(self):
        table = Table((50, 100, 150, 120), [100], [20], [Cell(0, 0, paragraphs=[paragraph(55, 113, ["cell"])])])
        shapes = [Shape("rect", (40, 90, 200, 200), fill=(9, 9, 9), z=5), Shape("rect", (300, 90, 400, 200), fill=(9, 9, 9), z=6)]
        names = [s.name.split()[0] for s in self.write(page([table], shapes=shapes)).slides[0].shapes]
        self.assertEqual(names, ["Shape", "Table", "Shape"])

    def test_cell_text_fits_the_row(self):
        for texts, height in ((["tight"], 11.0), (["two", "lines"], 21.0)):
            cell = Cell(0, 0, paragraphs=[paragraph(52, 109, texts, pitch=10, hard=True)], valign="middle")
            prs = self.write(page([Table((50, 100, 150, 100 + height), [100], [height], [cell])]))
            tc = next(s for s in prs.slides[0].shapes if s.has_table).table.cell(0, 0)._tc
            needed = (int(tc.tcPr.get("marT")) + int(tc.tcPr.get("marB"))) / EMU
            for p in tc.txBody.findall(qn("a:p")):
                size = max(int(r.get("sz")) for r in p.iter(qn("a:rPr"))) / 100
                lines = len(p.findall(qn("a:br"))) + 1
                needed += lines * 1.2 * size * int(p.pPr.find(qn("a:lnSpc"))[0].get("val")) / 100000
            self.assertLessEqual(needed, height + 0.1)

    def test_shapes_have_no_theme_style(self):
        shapes = [Shape("line", (50, 90, 200, 50), (255, 0, 0), 1.0, dash=True), Shape("rect", (50, 100, 90, 120), fill=(9, 9, 9), opacity=0.5)]
        prs = self.write(page(shapes=shapes))
        line, rect = prs.slides[0].shapes
        self.assertEqual(prs.slides[0].shapes._spTree.findall(".//" + qn("p:style")), [])
        self.assertEqual(line._element.spPr.find(qn("a:xfrm")).get("flipV"), "1")
        self.assertEqual(rect._element.find(".//" + qn("a:alpha")).get("val"), "50000")

    def test_corner_radius(self):
        prs = self.write(page(shapes=[Shape("round_rect", (50, 50, 150, 90), fill=BLACK, radius=10)]))
        self.assertAlmostEqual(prs.slides[0].shapes[0].adjustments[0], 0.25, delta=0.001)

    def test_text_stands_above_pictures(self):
        prs = self.write(page([paragraph(50, 60, ["Text"])], pictures=[Picture((40, 40, 200, 200), png(), "png", z=9)],
                              shapes=[Shape("rect", (0, 0, 300, 300), fill=(200, 200, 200), z=1)]))
        names = [s.name.split()[0] for s in prs.slides[0].shapes]
        self.assertEqual(names, ["Shape", "Picture", "Text"])

    def test_watermark_is_turned_transparent_and_behind(self):
        mark = Paragraph([Line([Run("DRAFT", "Arial", 40, opacity=0.25)], (200, 380, 340, 430), 416)], (200, 380, 340, 430))
        prs = self.write(page([paragraph(50, 60, ["Text"])],
                              free=[FreeText(mark, (200, 380, 340, 430), -45, behind=True)]))
        shape = prs.slides[0].shapes[0]
        self.assertEqual(shape.text_frame.text, "DRAFT")
        self.assertEqual(shape.rotation, 315)
        self.assertEqual(shape._element.find(".//" + qn("a:alpha")).get("val"), "25000")
        self.assertAlmostEqual((shape.left + shape.width / 2) / EMU, 270, delta=0.01)
        self.assertAlmostEqual((shape.top + shape.height / 2) / EMU, 405, delta=0.01)

    def test_links(self):
        plain, underlined, unsafe = (paragraph(50, y, ["link"]) for y in (60, 72, 84))
        for p, target in ((plain, "https://a.example/"), (underlined, "https://b.example/"), (unsafe, "javascript:x")):
            p.lines[0].runs[0].link = target
            p.lines[0].runs[0].underline = p is underlined
        prs = self.write(page([plain, underlined, unsafe]))
        targets = {r.target_ref for r in prs.slides[0].part.rels.values() if r.is_external}
        self.assertEqual(targets, {"https://a.example/", "https://b.example/"})
        self.assertEqual(len(prs.slides[0].shapes._spTree.findall(".//" + qn("a:rPr") + "/" + qn("a:hlinkClick"))), 1)
        self.assertEqual([s.name.split()[0] for s in prs.slides[0].shapes], ["Text", "Link"])

    def test_page_of_another_size_is_centred_without_distortion(self):
        shape = Shape("rect", (0, 0, 842, 595), fill=BLACK)
        prs = self.write(page(), page(), page(width=842.0, height=595.0, shapes=[shape]))
        self.assertAlmostEqual(prs.slide_width / EMU, 595, delta=0.1)
        rect = prs.slides[2].shapes[0]
        self.assertAlmostEqual(rect.width / rect.height, 842 / 595, delta=0.001)
        self.assertAlmostEqual((rect.top + rect.height / 2) / EMU, 421, delta=0.1)

    def test_slide_size_limits(self):
        self.assertEqual(slide_size([page(width=8064.0, height=4032.0)]), (4032.0, 2016.0))
        self.assertEqual(slide_size([page(width=36.0, height=72.0)]), (72.0, 144.0))

    def test_background_title_and_control_characters(self):
        prs = self.write(page([paragraph(50, 60, ["a\x00b\ufffe"])], background=(10, 20, 30)), title="Report")
        self.assertEqual(self.boxes(prs.slides[0])[0].text_frame.text, "ab")
        self.assertEqual(str(prs.slides[0].background.fill.fore_color.rgb), "0A141E")
        self.assertEqual(prs.core_properties.title, "Report")
        with zipfile.ZipFile(self.path) as archive:
            self.assertIsNone(archive.testzip())

    def test_empty_document_page(self):
        self.assertEqual(len(self.write(page()).slides), 1)


if __name__ == "__main__":
    unittest.main()
