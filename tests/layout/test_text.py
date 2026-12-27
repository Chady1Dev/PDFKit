"""Fonts (F1-F5) and paragraphs (M1-M6) of the layout analysis."""

import unittest

import pymupdf

from tests.layout.pages import (analyze, blocks, fill, new_page, paragraphs, prose, put, rule, text_of)
from python_engine.layout.fonts import MONO, SANS, SERIF, FontBook, fit_width, text_width
from python_engine.layout.text import Piece, read_text


def runs(page):
    return [r for p in paragraphs(page) for line in p.lines for r in line.runs]


class FontTests(unittest.TestCase):
    def test_standard_families(self):
        page = new_page()
        for n, font in enumerate(("helv", "tiro", "cour")):
            put(page, 72, 100 + 60 * n, "Words in one of the fonts", font=font)
        self.assertEqual([r.font for r in runs(analyze(page)[0])], [SANS, SERIF, MONO])

    def test_bold_italic_colour(self):
        page = new_page()
        put(page, 72, 100, "Heavy words", font="hebo", color=(1, 0, 0))
        put(page, 72, 160, "Slanted words", font="tiit")
        first, second = runs(analyze(page)[0])
        self.assertEqual((first.bold, first.italic, first.color), (True, False, (255, 0, 0)))
        self.assertEqual((second.bold, second.italic), (False, True))

    def test_names(self):
        book = FontBook()
        for name, family, bold in (("ABCDEF+AdobeClean-Bold", SANS, True), ("Foo-Black", None, True),
                                   ("Foo-Heavy", None, True), ("Georgia", SERIF, False)):
            face = book.face(name)
            self.assertEqual(face.bold, bold, name)
            if family:
                self.assertEqual(face.family, family, name)

    def test_look_is_measured_without_a_name(self):
        for font, bold, italic in (("helv", False, False), ("hebo", True, False), ("heit", False, True)):
            page = new_page()
            put(page, 72, 100, "Hidden multilingual handling", 12, font)
            piece = read_text(page, FontBook()).pieces[0]
            glyphs = [g._replace(style=g.style._replace(font="Type3 (4 0 R)")) for g in piece.glyphs]
            glyphs[3] = glyphs[3]._replace(style=glyphs[3].style._replace(font="Type3 (5 0 R)"))
            book = FontBook()
            book.measure_looks(page, [Piece(glyphs, 0)])
            for name in ("Type3 (4 0 R)", "Type3 (5 0 R)"):
                self.assertEqual((book.face(name).bold, book.face(name).italic), (bold, italic), font)

    def test_width_is_kept(self):
        page = new_page()
        put(page, 72, 100, "Condensed letters keep their width", 12,
            morph=(pymupdf.Point(72, 100), pymupdf.Matrix(0.9, 1)))
        line = paragraphs(analyze(page)[0])[0].lines[0]
        run = line.runs[0]
        wanted = 0.9 * pymupdf.get_text_length("Condensed letters keep their width", "helv", 12)
        got = text_width(line.text, run.font, run.size, run.bold, run.italic, run.spacing, run.scale)
        self.assertAlmostEqual(got, wanted, delta=0.02 * wanted)

    def test_fit_stays_readable(self):
        face = FontBook().face("Helvetica")
        fit = fit_width("Some text", face, 11, 300)
        self.assertLessEqual(fit.scale, 1.15)
        self.assertLessEqual(fit.spacing, 0.04 * 11 + 0.05)

    def test_subscript_and_control_characters(self):
        page = new_page()
        x = put(page, 72, 100, "H", 12)
        x = put(page, x, 103, "2", 8)
        put(page, x, 100, "O is water", 12)
        found = runs(analyze(page)[0])
        self.assertTrue(any(r.text == "2" and (r.subscript or r.rise < 0) for r in found))
        self.assertFalse(any(c in r.text for r in found for c in "\r\n"))


class MarkTests(unittest.TestCase):
    def test_underline_and_strike(self):
        page = new_page()
        end = put(page, 72, 100, "Underlined")
        rule(page, 72, 102, end)
        end = put(page, 72, 160, "Struck")
        rule(page, 72, 156.5, end)
        result = analyze(page)[0]
        first, second = runs(result)
        self.assertTrue(first.underline and not first.strike)
        self.assertTrue(second.strike and not second.underline)
        self.assertEqual(result.shapes, [])

    def test_cell_border_is_no_underline(self):
        page = new_page()
        put(page, 72, 100, "Weekday")
        for x in range(60, 240, 45):  # a border drawn cell by cell
            rule(page, x, 102, x + 45)
        self.assertFalse(any(r.underline for r in runs(analyze(page)[0])))

    def test_highlight(self):
        page = new_page()
        x = put(page, 72, 100, "Some ")
        width = pymupdf.get_text_length("marked", "helv", 11)
        fill(page, x, 90, x + width, 103, (1, 1, 0))
        x = put(page, x, 100, "marked")
        put(page, x, 100, " words")
        self.assertEqual([r.text.strip() for r in runs(analyze(page)[0]) if r.highlight], ["marked"])


class ParagraphTests(unittest.TestCase):
    def test_lines_join(self):
        page = new_page()
        y = prose(page, 72, 100, 400, 5)
        prose(page, 72, y + 12, 400, 4)
        found = paragraphs(analyze(page)[0])
        self.assertEqual([len(p.lines) for p in found], [5, 4])
        self.assertTrue(all(p.align == "left" for p in found))
        self.assertAlmostEqual(found[0].line_height, 14.3, delta=0.2)
        self.assertFalse(any(line.hard_break for line in found[0].lines[:-1]))

    def test_justified_with_indent(self):
        page = new_page()
        prose(page, 72, 100, 400, 6, justify=True, indent=20)
        found = paragraphs(analyze(page)[0])
        self.assertEqual(len(found), 1)
        self.assertEqual(found[0].align, "justify")
        self.assertAlmostEqual(found[0].first_indent, 20, delta=1)

    def test_centre_and_right(self):
        page = new_page()
        prose(page, 72, 300, 450, 5)
        for n, text in enumerate(("A long title in the middle", "with a second line")):
            put(page, 0, 100 + 16 * n, text, center=297)
        for n, text in enumerate(("Signed at the right side", "by nobody")):
            put(page, 0, 200 + 16 * n, text, right=522)
        found = paragraphs(analyze(page)[0])
        self.assertEqual([p.align for p in found][:2], ["center", "right"])

    def test_lists(self):
        page = new_page()
        items = [("·", "First point"), ("·", "Second point"), ("1.", "Third point"), ("[4]", "Fourth point")]
        for n, (marker, text) in enumerate(items):
            put(page, 72, 100 + 18 * n, marker)
            put(page, 95, 100 + 18 * n, text)
        found = paragraphs(analyze(page)[0])
        self.assertEqual(["".join(r.text for r in p.marker or []).strip() for p in found], ["·", "·", "1.", "[4]"])
        self.assertTrue(all(abs(p.box[0] - 95) < 1.5 and abs(p.marker_x - 72) < 3 for p in found))

    def test_hollow_bullet(self):
        page = new_page()
        for n in range(3):
            put(page, 90, 100 + 18 * n, "o", font="cour")
            put(page, 108, 100 + 18 * n, "Nested point")
        found = paragraphs(analyze(page)[0])
        self.assertEqual(len(found), 3)
        self.assertTrue(all(p.marker for p in found))

    def test_contents_stay_apart(self):
        page = new_page()
        for n in range(5):
            put(page, 72, 100 + 14 * n, f"Chapter {'abcde'[n]} " + "." * 100)
            put(page, 0, 100 + 14 * n, str(n + 3), right=480)
        self.assertEqual(len(blocks(analyze(page)[0])), 5)

    def test_tab_between_two_ends(self):
        page = new_page()
        prose(page, 72, 100, 450, 4)
        put(page, 72, 200, "Senior clerk", font="hebo")
        put(page, 0, 200, "2019", right=520)
        line = paragraphs(analyze(page)[0])[-1].lines[0]
        self.assertIn("\t2019", line.text)

    def test_divided_word(self):
        page = new_page()
        for n in range(3):  # the undivided word shows that the hyphen is only for the line end
            prose(page, 72, 300 + 80 * n, 400, 4)
        put(page, 72, 100, "The measurement was good and it was clear that a new measure-")
        put(page, 72, 114.3, "ment would not change the final result in any way at all.")
        first = paragraphs(analyze(page)[0])[0]
        self.assertEqual(len(first.lines), 2)
        self.assertEqual(first.lines[0].text[-1], "\u00ad")


if __name__ == "__main__":
    unittest.main()
