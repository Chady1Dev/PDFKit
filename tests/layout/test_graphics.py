"""Pictures and drawings (R1-R5), fallbacks (E1, E2) and damaged input of the layout analysis."""

import io
import time
import unittest
from unittest import mock

import pymupdf
from PIL import Image

from tests.layout.pages import (analyze, blocks, fill, new_page, paragraphs, photo, prose, put, rule, text_of)
from python_engine.layout import analyze as module
from python_engine.layout.analyze import analyze_document


class PictureTests(unittest.TestCase):
    def test_photo_is_kept(self):
        page = new_page()
        put(page, 72, 60, "A photo")
        page.insert_image((100, 100, 260, 220), stream=photo())
        picture, = analyze(page)[0].pictures
        self.assertEqual(picture.ext, "jpg")
        self.assertTrue(all(abs(a - b) < 1 for a, b in zip(picture.box, (100, 100, 260, 220))))

    def test_transparency_is_kept(self):
        page = new_page()
        image = Image.new("RGBA", (60, 60), (255, 0, 0, 0))
        image.paste((255, 0, 0, 255), (0, 0, 30, 60))
        data = io.BytesIO()
        image.save(data, "PNG")
        put(page, 72, 60, "Half of it")
        page.insert_image((100, 100, 160, 160), stream=data.getvalue())
        picture, = analyze(page)[0].pictures
        got = Image.open(io.BytesIO(picture.data)).convert("RGBA")
        self.assertEqual(got.getpixel((int(got.width * 0.9), got.height // 2))[3], 0)
        self.assertGreater(got.getpixel((int(got.width * 0.2), got.height // 2))[3], 250)

    def test_background_card_is_whole(self):
        """Clips of form fields on a transparent picture do not cut it."""
        page = new_page()
        image = Image.new("RGBA", (300, 200), (200, 210, 230, 255))
        image.putpixel((0, 0), (0, 0, 0, 0))
        data = io.BytesIO()
        image.save(data, "PNG")
        page.insert_image((100, 100, 400, 300), stream=data.getvalue())
        field = pymupdf.Widget()
        field.field_name, field.field_type = "name", pymupdf.PDF_WIDGET_TYPE_TEXT
        field.rect, field.field_value = pymupdf.Rect(150, 150, 300, 200), "Text"
        page.add_widget(field)
        document = pymupdf.open("pdf", page.parent.tobytes())
        picture = max(analyze_document(document).pages[0].pictures, key=lambda p: p.box[2] - p.box[0])
        self.assertTrue(all(abs(a - b) < 1 for a, b in zip(picture.box, (100, 100, 400, 300))))

    def test_simple_shapes_stay_editable(self):
        page = new_page()
        put(page, 72, 60, "Two shapes")
        page.draw_rect((100, 100, 200, 150), color=(1, 0, 0), fill=(0, 0, 1), width=2)
        rule(page, 100, 200, 300, 1.5)
        result = analyze(page)[0]
        self.assertEqual([s.kind for s in result.shapes], ["rect", "line"])
        self.assertEqual((result.shapes[0].fill, result.shapes[0].stroke), ((0, 0, 255), (255, 0, 0)))
        self.assertEqual(result.pictures, [])

    def test_drawing_holds_no_text_and_no_other_layer(self):
        page = new_page()
        fill(page, 90, 90, 320, 260, (0.5, 1, 0.5))
        page.draw_polyline([(100, 200), (150, 120), (210, 230), (300, 140)], color=(1, 0, 0), width=3)
        put(page, 140, 180, "Label")
        result = analyze(page)[0]
        picture, = result.pictures
        self.assertTrue(picture.is_drawing)
        image = Image.open(io.BytesIO(picture.data)).convert("RGBA")
        colours = {p[:3] for _, p in image.getcolors(1 << 24) if p[3] > 250}
        self.assertFalse(any(g > 200 and r < 200 for r, g, _ in colours), "the box behind is in the picture")
        self.assertFalse(any(max(c) < 60 for c in colours), "the text is in the picture")

    def test_background_colour(self):
        page = new_page()
        fill(page, 0, 0, 595, 842, (0.2, 0.4, 0.6))
        put(page, 72, 100, "Light on dark", color=(1, 1, 1))
        result = analyze(page)[0]
        self.assertEqual(result.background, (51, 102, 153))
        self.assertEqual(result.shapes, [])

    def test_watermark_keeps_its_place_in_the_stack(self):
        """Letters of other texts at the same point do not change the order."""
        page = new_page()
        turn = pymupdf.Matrix(1, 1).prerotate(45)
        put(page, 150, 500, "SAMPLE ONLY", 60, color=(0.8, 0.8, 0.8), morph=(pymupdf.Point(150, 500), turn))
        page.insert_image((200, 300, 350, 420), stream=photo())
        put(page, 150, 500, "Start")
        prose(page, 72, 600, 400, 4)
        result = analyze(page)[0]
        mark, = result.free
        self.assertTrue(mark.behind)
        self.assertLess(mark.z, result.pictures[0].z)

    def test_covered_text_is_hidden(self):
        page = new_page()
        put(page, 72, 100, "Nobody sees this")
        fill(page, 60, 80, 300, 110, (0, 0, 0))
        put(page, 72, 200, "Everybody sees this")
        document = pymupdf.open("pdf", page.parent.tobytes())
        self.assertEqual([text_of(p) for p in paragraphs(analyze_document(document).pages[0])], ["Everybody sees this"])


class RotationTests(unittest.TestCase):
    def test_coordinates_as_displayed(self):
        page = new_page()
        put(page, 100, 200, "Upright in the file")
        page.set_rotation(90)
        result = analyze(page)[0]
        self.assertEqual((round(result.width), round(result.height)), (842, 595))
        self.assertEqual(round(result.free[0].angle) % 360, 90)


class FallbackTests(unittest.TestCase):
    def test_scan_is_one_picture(self):
        page = new_page()
        page.insert_image(page.rect, stream=photo(300, 424))
        result = analyze(page)[0]
        self.assertEqual(len(result.pictures), 1)
        self.assertEqual(blocks(result), [])

    def test_failure_costs_only_one_step(self):
        page = new_page()
        prose(page, 72, 100, 400, 4)
        with mock.patch.object(module, "find_ruled", side_effect=ValueError("broken")), \
                mock.patch.object(module, "read_pictures", side_effect=ValueError("broken")), \
                self.assertLogs(level="WARNING"):
            result = analyze(page)[0]
        self.assertEqual(len(paragraphs(result)), 1)

    def test_failure_of_the_order_keeps_every_line(self):
        page = new_page()
        prose(page, 72, 100, 400, 4)
        with mock.patch.object(module, "split_page", side_effect=ValueError("broken")), self.assertLogs(level="ERROR"):
            result = analyze(page)[0]
        self.assertEqual(result.bands, [])
        self.assertGreaterEqual(len(result.free), 1)


class DamagedInputTests(unittest.TestCase):
    def test_empty_page_and_empty_objects(self):
        document = pymupdf.open()
        new_page(document)
        page = new_page(document)
        page.draw_line((100, 100), (100, 100))
        page.draw_rect((50, 50, 50, 90), fill=(1, 0, 0))
        put(page, 72, 300, "   ")
        put(page, 72, 400, "tiny", 0.01)
        put(page, 72, 200, "Still here")
        first, second = analyze_document(pymupdf.open("pdf", document.tobytes())).pages
        self.assertEqual((first.bands, first.pictures, first.shapes), ([], [], []))
        self.assertIn("Still here", " ".join(text_of(p) for p in paragraphs(second)))

    def test_truncated_file(self):
        document = pymupdf.open()
        for _ in range(3):
            page = new_page(document)
            prose(page, 72, 100, 400, 10)
            page.insert_image((100, 400, 300, 500), stream=photo())
        data = document.tobytes()
        for part in (0.4, 0.7, 0.95):
            try:
                damaged = pymupdf.open("pdf", data[:int(part * len(data))])
                count = len(damaged)
            except Exception:
                continue  # the caller reports files that cannot be opened
            self.assertEqual(len(analyze_document(damaged).pages), count)

    def test_locked_file(self):
        page = new_page()
        put(page, 72, 100, "Secret")
        data = page.parent.tobytes(encryption=pymupdf.PDF_ENCRYPT_AES_256, user_pw="user", owner_pw="owner")
        with self.assertRaisesRegex(ValueError, "password"):
            analyze_document(pymupdf.open("pdf", data))
        document = pymupdf.open("pdf", data)
        document.authenticate("user")
        self.assertEqual(len(paragraphs(analyze_document(document).pages[0])), 1)

    def test_very_many_drawings(self):
        page = new_page()
        parts = [f"{20 + n % 180 * 3} {40 + n // 180 * 6} m {22 + n % 180 * 3} {43 + n // 180 * 6} l S"
                 for n in range(20000)]
        put(page, 72, 30, "Map")
        document = page.parent
        xref = document.get_new_xref()
        document.update_object(xref, "<<>>")
        document.update_stream(xref, ("q " + " ".join(parts) + " Q").encode())
        page.set_contents(xref)
        put(page, 72, 30, "Map")
        start = time.time()
        result = analyze(page)[0]
        self.assertLess(time.time() - start, 30)
        self.assertGreaterEqual(len(result.pictures), 1)
        self.assertLess(len(result.shapes), 200)


if __name__ == "__main__":
    unittest.main()
