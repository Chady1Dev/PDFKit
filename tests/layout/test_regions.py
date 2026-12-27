"""Columns, header and footer (S1-S3) and tables (T1-T3) of the layout analysis."""

import unittest

import pymupdf

from tests.layout.pages import (analyze, blocks, cell_at, cell_texts, fill, new_page, paragraphs, prose, put, rule,
                                tables, text_of)

ROWS = [("Item", "Unit", "Price", "Total"), ("Boards", "12", "4.50", "54.00"), ("Nails", "3", "1.20", "3.60"),
        ("Paint", "2", "18.00", "36.00"), ("Brushes", "5", "2.75", "13.75")]
EDGES = [72, 200, 290, 380, 470]


def draw_rows(page, rows, y, pitch=22, edges=EDGES):
    for n, row in enumerate(rows):
        for c, text in enumerate(row):
            if text and c == 0:
                put(page, edges[0] + 5, y + pitch * n, text)
            elif text:
                put(page, 0, y + pitch * n, text, right=edges[c + 1] - 5)


class RegionTests(unittest.TestCase):
    def test_two_columns(self):
        page = new_page()
        put(page, 0, 70, "One title over both columns", 18, center=297)
        prose(page, 60, 120, 225, 20)
        prose(page, 310, 120, 225, 18)
        bands = analyze(page)[0].bands
        self.assertEqual([len(b.columns) for b in bands], [1, 2])
        self.assertTrue(all(len(c.blocks) == 1 for c in bands[1].columns))

    def test_header_and_footer(self):
        document = pymupdf.open()
        for n in range(4):
            page = new_page(document)
            put(page, 72, 40, "Yearly report")
            put(page, 0, 815, f"Page {n + 1}", center=297)
            prose(page, 72, 120 + 10 * n, 450, 10 + n)
        for page in analyze(document):
            self.assertEqual(len(page.header), 1)
            self.assertEqual(len(page.footer), 1)
            self.assertEqual(len(paragraphs(page)), 1)

    def test_label_and_value_is_no_column(self):
        page = new_page()
        for n in range(4):
            put(page, 72, 100 + 40 * n, f"Name {'abcd'[n]}:")
            put(page, 300, 100 + 40 * n, "value")
        self.assertTrue(all(len(b.columns) == 1 for b in analyze(page)[0].bands))


class TableTests(unittest.TestCase):
    def grid(self, page, ys, color=(0, 0, 0)):
        for y in ys:
            rule(page, EDGES[0], y, EDGES[-1], color=color)
        for x in EDGES:
            page.draw_line((x, ys[0]), (x, ys[-1]), color=color, width=0.7)

    def test_ruled(self):
        page = new_page()
        self.grid(page, [100 + 22 * n for n in range(6)])
        draw_rows(page, ROWS, 115)
        result = analyze(page)[0]
        table, = tables(result)
        self.assertEqual(cell_texts(table), [list(r) for r in ROWS])
        self.assertAlmostEqual(cell_at(table, 1, 1).borders[1][0], 0.7, delta=0.1)
        self.assertEqual(result.shapes, [])
        self.assertEqual({p.align for r in (1, 2) for p in cell_at(table, r, 2).paragraphs}, {"right"})

    def test_merged_cell(self):
        page = new_page()
        for y in (100, 122, 144, 166):
            rule(page, 72 if y != 144 else 200, y, 470)
        for x in (72, 200, 470):
            page.draw_line((x, 100), (x, 166), color=(0, 0, 0), width=0.7)
        put(page, 80, 115, "Name")
        put(page, 210, 115, "Value")
        put(page, 80, 148, "Both")
        put(page, 210, 137, "First")
        put(page, 210, 159, "Second")
        table, = tables(analyze(page)[0])
        self.assertEqual(cell_at(table, 2, 0).row_span, 2)

    def test_fill_from_several_rectangles(self):
        """Word paints the shading of a cell line by line."""
        page = new_page()
        grey, dark = (0.8, 0.8, 0.8), (0.4, 0.5, 0.7)
        for x0, x1 in ((72, 200), (201, 470)):
            fill(page, x0, 100, x1, 120, dark)
            for n in range(3):
                fill(page, x0, 121 + 14 * n, x1, 135 + 14 * n, grey)
                fill(page, x0 + 5, 121 + 14 * n, x1 - 5, 134 + 14 * n, grey)
        for y in (99.5, 120.5, 163.5):
            fill(page, 71, y, 471, y + 1, (0, 0, 0))
        for x in (71, 200, 470):
            fill(page, x, 99.5, x + 1, 164.5, (0, 0, 0))
        put(page, 80, 114, "Name")
        put(page, 210, 114, "Value")
        for n in range(3):
            put(page, 80, 132 + 14 * n, f"left {n}")
            put(page, 210, 132 + 14 * n, f"right {n}")
        result = analyze(page)[0]
        table, = tables(result)
        self.assertEqual(len(table.row_heights), 2)
        self.assertEqual(cell_at(table, 1, 0).fill, (204, 204, 204))
        self.assertEqual(result.shapes, [])

    def test_row_lines_only(self):
        page = new_page()
        for y in (100, 122, 210):
            rule(page, 72, y, 470)
        draw_rows(page, ROWS, 115)
        table, = tables(analyze(page)[0])
        self.assertEqual(cell_texts(table), [list(r) for r in ROWS])

    def test_row_colours_only(self):
        page = new_page()
        for n in range(0, 5, 2):
            fill(page, 72, 100 + 22 * n, 470, 122 + 22 * n)
        draw_rows(page, ROWS, 115)
        table, = tables(analyze(page)[0])
        self.assertEqual(cell_texts(table), [list(r) for r in ROWS])
        self.assertEqual([bool(cell_at(table, n, 0).fill) for n in range(5)], [True, False, True, False, True])

    def test_aligned_text(self):
        page = new_page()
        draw_rows(page, ROWS, 115)
        table, = tables(analyze(page)[0])
        self.assertEqual(cell_texts(table), [list(r) for r in ROWS])

    def test_rules_above_subtotals(self):
        """Lines under some columns do not cut a table; they are borders of its cells."""
        page = new_page()
        rows = ROWS + [("Subtotal", "", "", "107.35"), ("Wood", "4", "9.00", "36.00"), ("Glue", "1", "6.10", "6.10"),
                       ("Subtotal", "", "", "42.10"), ("Sum", "", "", "149.45")]
        for y in (208, 268):
            rule(page, 290, y, 470)
        draw_rows(page, rows, 115, pitch=20)
        result = analyze(page)[0]
        table, = tables(result)
        self.assertEqual(cell_texts(table), [list(r) for r in rows])
        self.assertEqual([c for c in range(4) if cell_at(table, 5, c).borders[1]], [2, 3])
        self.assertEqual([c for c in range(4) if cell_at(table, 8, c).borders[1]], [2, 3])
        self.assertEqual(result.shapes, [])

    def test_statement_with_indented_items(self):
        """Items start further right than subtotals, and brackets hang over the numbers."""
        page = new_page()
        rows = [("Income", "2025", "2024"), ("Sales", "1840", "1519"), ("Cost of sales", "(1213)", "(1041)"),
                ("Gross profit", "627", "478"), ("Office", "(184)", "(152)"), ("Marketing", "(98)", "(83)"),
                ("Other income", "21", "10"), ("Profit", "366", "253")]
        for n, (name, *numbers) in enumerate(rows):
            put(page, 72 if n in (0, 3, 7) else 86, 115 + 22 * n, name)
            for right, number in zip((350, 450), numbers):
                hang = 3.7 if number.endswith(")") else 0
                put(page, 0, 115 + 22 * n, number, right=right + hang)
        table, = tables(analyze(page)[0])
        self.assertEqual(cell_texts(table), [list(r) for r in rows])

    def test_prose_columns_are_no_table(self):
        page = new_page()
        prose(page, 60, 120, 225, 8)
        prose(page, 310, 120, 225, 8)
        self.assertEqual(tables(analyze(page)[0]), [])

    def test_bars_are_no_table(self):
        page = new_page()
        for n in range(5):
            rule(page, 72, 100 + 30 * n, 400, color=(0.8, 0.8, 0.8))
            put(page, 50, 103 + 30 * n, str(40 - 10 * n))
        for n, height in enumerate((90, 40, 110, 65)):
            fill(page, 90 + 70 * n, 220 - height, 130 + 70 * n, 220, (0, 0.5, 0.9))
            put(page, 95 + 70 * n, 235, f"Q{n + 1}")
        self.assertEqual(tables(analyze(page)[0]), [])

    def test_listing_is_no_table(self):
        page = new_page()
        fill(page, 60, 85, 500, 260)
        for n in range(10):
            put(page, 70, 100 + 14 * n, f"{n + 1:2}", font="cour")
            put(page, 110, 100 + 14 * n, "value = station.read(day)", font="cour")
        result = analyze(page)[0]
        self.assertEqual(tables(result), [])
        self.assertEqual(len(result.shapes), 1)


if __name__ == "__main__":
    unittest.main()
