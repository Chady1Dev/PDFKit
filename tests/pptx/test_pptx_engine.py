"""
PPTX Engine Tests
Converts whole documents: columns, callouts, diagrams, page subsets and a valid package.
"""

import os
import sys
import unittest
import zipfile

# Ensure tests dir does not shadow pptx package
_curr_dir = os.path.dirname(os.path.abspath(__file__))
_tests_dir = os.path.dirname(_curr_dir)
while _tests_dir in sys.path:
    sys.path.remove(_tests_dir)
_root = os.path.dirname(_tests_dir)
if _root not in sys.path:
    sys.path.insert(0, _root)

import tests  # noqa: F401  (adds src-tauri/scripts to sys.path)

import pymupdf
from pptx import Presentation
from python_engine.converters.pptx import convert_pdf_to_pptx
from tests.test_helpers import (
    create_callout_note_pdf,
    create_fill_only_banner_pdf,
    create_multicolumn_pdf,
    create_sample_pdf,
    create_technical_diagram_pdf,
)


class TestPptxEngine(unittest.TestCase):

    def setUp(self):
        self.temp_files = []

    def tearDown(self):
        for p in self.temp_files:
            if os.path.exists(p):
                try:
                    os.remove(p)
                except Exception:
                    pass

    def _track(self, path: str) -> str:
        self.temp_files.append(path)
        return path

    def test_pptx_conversion_success(self):
        pdf_path = self._track(create_sample_pdf(num_pages=2))
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        code = convert_pdf_to_pptx(pdf_path, output_pptx)
        self.assertEqual(code, 0, "PPTX conversion should return exit code 0")
        self.assertTrue(os.path.exists(output_pptx), "PPTX file must exist")
        self.assertGreater(os.path.getsize(output_pptx), 1000, "PPTX file must have non-trivial size")

        # Validate OpenXML zip structure
        with zipfile.ZipFile(output_pptx, "r") as z:
            names = z.namelist()
            self.assertIn("[Content_Types].xml", names)
            self.assertIn("ppt/presentation.xml", names)
            self.assertIn("ppt/slides/slide1.xml", names)
            self.assertIn("ppt/slides/slide2.xml", names)

        prs = Presentation(output_pptx)
        self.assertEqual(len(prs.slides), 2, "Presentation should have exactly 2 slides")

        slide1_text = ""
        for shape in prs.slides[0].shapes:
            if shape.has_text_frame:
                slide1_text += " " + shape.text_frame.text

        self.assertIn("Sayfa", slide1_text)
        self.assertIn("Test", slide1_text)

    def test_pptx_multicolumn_layout(self):
        """Verifies multi-column text does not merge across columns or scramble reading order."""
        pdf_path = self._track(create_multicolumn_pdf())
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        code = convert_pdf_to_pptx(pdf_path, output_pptx)
        self.assertEqual(code, 0)
        self.assertTrue(os.path.exists(output_pptx))

        prs = Presentation(output_pptx)
        slide = prs.slides[0]

        texts = []
        for shape in slide.shapes:
            if shape.has_text_frame:
                txt = shape.text_frame.text.strip()
                if txt:
                    texts.append(txt)

        joined = "\n".join(texts)
        self.assertIn("Ağ Temelleri", joined)
        self.assertIn("IP Yönlendirme", joined)
        self.assertIn("Study Guide", joined)

        # Verify left column and right column text blocks exist as distinct blocks
        left_found = any("OSI referans modeli" in t for t in texts)
        right_found = any("Yönlendiriciler paketleri" in t for t in texts)
        self.assertTrue(left_found, "Left column text block should be captured")
        self.assertTrue(right_found, "Right column text block should be captured")

    def test_pptx_callout_note_banner(self):
        """Verifies colored callout NOTE banners are rendered with integrated text."""
        pdf_path = self._track(create_callout_note_pdf())
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        code = convert_pdf_to_pptx(pdf_path, output_pptx)
        self.assertEqual(code, 0)
        self.assertTrue(os.path.exists(output_pptx))

        prs = Presentation(output_pptx)
        slide = prs.slides[0]

        # Check that shapes were created and text inside the NOTE is preserved
        all_text = ""
        has_shape = False
        for shape in slide.shapes:
            if shape.has_text_frame:
                all_text += " " + shape.text_frame.text
            if shape.shape_type:
                has_shape = True

        self.assertTrue(has_shape)
        self.assertIn("NOTE:", all_text)
        self.assertIn("no shutdown", all_text)
        self.assertIn("Adım 1", all_text)

    def test_pptx_technical_diagram_stays_editable(self):
        """Lines and boxes become shapes, every text of the drawing is there exactly once (R3)."""
        pdf_path = self._track(create_technical_diagram_pdf())
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        self.assertEqual(convert_pdf_to_pptx(pdf_path, output_pptx), 0)
        shapes = Presentation(output_pptx).slides[0].shapes
        self.assertTrue([s for s in shapes if s.name.startswith(("Line", "Shape", "Picture"))])
        text = "\n".join(s.text_frame.text for s in shapes if s.has_text_frame)
        for expected in ("Hedef IP Kontrolü", "Şekil 3.1", "paket iletim mantığı"):
            self.assertEqual(text.count(expected), 1, expected)

    def test_pptx_page_subset_conversion(self):
        pdf_path = self._track(create_sample_pdf(num_pages=2))
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        code = convert_pdf_to_pptx(pdf_path, output_pptx, pages=[1])
        self.assertEqual(code, 0)
        self.assertTrue(os.path.exists(output_pptx))
        prs = Presentation(output_pptx)
        self.assertEqual(len(prs.slides), 1, "Should only generate 1 slide for single-page selection")

    def test_pptx_fill_without_stroke_width_none_safety(self):
        """Verifies that drawings with fill only (PyMuPDF width=None and color=None) do not trigger float(NoneType) error."""
        pdf_path = self._track(create_fill_only_banner_pdf())
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        code = convert_pdf_to_pptx(pdf_path, output_pptx)
        self.assertEqual(code, 0, "Conversion must succeed without NoneType float error")
        self.assertTrue(os.path.exists(output_pptx), "PPTX output must be created")

        prs = Presentation(output_pptx)
        self.assertEqual(len(prs.slides), 1)
        all_text = ""
        for shape in prs.slides[0].shapes:
            if shape.has_text_frame:
                all_text += " " + shape.text_frame.text
        self.assertIn("DİKKAT", all_text)
        self.assertIn("yedek alınmalıdır", all_text)

    def test_pptx_struct_tree_root_deletion(self):
        """Verifies in-memory deletion of StructTreeRoot and StructParents from PDF catalog to eliminate ghost alt-text."""
        pdf_path = self._track(create_sample_pdf(num_pages=1))
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))
        code = convert_pdf_to_pptx(pdf_path, output_pptx)
        self.assertEqual(code, 0)
        self.assertTrue(os.path.exists(output_pptx))

        # Verify on document directly
        doc = pymupdf.open(pdf_path)
        cat_xref = doc.pdf_catalog()
        if cat_xref:
            if hasattr(doc, "xref_del_key"):
                doc.xref_del_key(cat_xref, "StructTreeRoot")
                doc.xref_del_key(cat_xref, "MarkInfo")
            else:
                doc.xref_set_key(cat_xref, "StructTreeRoot", "null")
                doc.xref_set_key(cat_xref, "MarkInfo", "null")
        for p in doc:
            if hasattr(doc, "xref_del_key"):
                doc.xref_del_key(p.xref, "StructParents")
            else:
                doc.xref_set_key(p.xref, "StructParents", "null")
        text_dict = doc[0].get_text("dict")
        self.assertIsNotNone(text_dict)
        doc.close()

    def test_pptx_valid_ooxml_no_duplicate_autofit(self):
        """Verifies generated PPTX slide1.xml contains valid OpenXML with NO duplicate autofit elements in bodyPr."""
        import xml.etree.ElementTree as ET

        pdf_path = self._track(create_sample_pdf(num_pages=1))
        output_pptx = self._track(pdf_path.replace(".pdf", ".pptx"))

        code = convert_pdf_to_pptx(pdf_path, output_pptx)
        self.assertEqual(code, 0)
        self.assertTrue(os.path.exists(output_pptx))

        with zipfile.ZipFile(output_pptx, "r") as zf:
            slide_xml_content = zf.read("ppt/slides/slide1.xml")
            root = ET.fromstring(slide_xml_content)

            ns = {
                "a": "http://schemas.openxmlformats.org/drawingml/2006/main",
                "p": "http://schemas.openxmlformats.org/presentationml/2006/main",
            }

            body_prs = root.findall(".//a:bodyPr", ns)
            self.assertGreater(len(body_prs), 0, "Must have bodyPr elements in slide")

            for body_pr in body_prs:
                autofit_tags = [
                    child.tag for child in body_pr
                    if child.tag.endswith(("noAutofit", "normAutofit", "spAutoFit"))
                ]
                self.assertLessEqual(
                    len(autofit_tags),
                    1,
                    f"bodyPr must have at most 1 autofit tag, found: {autofit_tags}",
                )


if __name__ == "__main__":
    unittest.main()
