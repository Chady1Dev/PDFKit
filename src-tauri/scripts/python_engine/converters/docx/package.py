"""
The Word file itself: zip parts, relations, styles and settings. Knows nothing about PDF pages.
"""

import hashlib
import zipfile
from datetime import datetime, timezone
from typing import Dict, List, Tuple
from xml.sax.saxutils import escape

from python_engine.common.progress import clean_xml_text

NAMESPACES = (
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" '
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    'xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" '
    'xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" '
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" '
    'xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" '
    'mc:Ignorable="w14"'
)
_HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n'
_REL = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
_CONTENT = "application/vnd.openxmlformats-officedocument.wordprocessingml."
_MIME = {"png": "image/png", "jpeg": "image/jpeg"}

_STYLES = (
    '<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
    '<w:docDefaults><w:rPrDefault><w:rPr>'
    '<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="Arial" w:cs="Arial"/>'
    '<w:sz w:val="20"/><w:szCs w:val="20"/>{lang}</w:rPr></w:rPrDefault>'
    '<w:pPrDefault><w:pPr><w:widowControl w:val="0"/><w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault>'
    '</w:docDefaults>'
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>'
    '<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont">'
    '<w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style>'
    '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/>'
    '<w:uiPriority w:val="99"/><w:semiHidden/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar>'
    '<w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/>'
    '<w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>'
    '</w:styles>'
)

# Columns keep the height they have in the PDF instead of being levelled by Word
_SETTINGS = (
    '<w:settings xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
    '<w:hideSpellingErrors/><w:hideGrammaticalErrors/>'
    '<w:defaultTabStop w:val="720"/><w:characterSpacingControl w:val="doNotCompress"/>'
    '<w:compat><w:noColumnBalance/>'
    '<w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/>'
    '</w:compat></w:settings>'
)


def text(value: str) -> str:
    """Escaped text that is allowed in XML."""
    return escape(clean_xml_text(value))


def attribute(value: str) -> str:
    return escape(clean_xml_text(value), {'"': "&quot;"})


class Part:
    """An XML part with its own relations: the document, a header or a footer."""

    def __init__(self, package: "Package", name: str):
        self.package = package
        self.name = name
        self.relations: List[Tuple[str, str, str]] = []  # id, type, target
        self._known: Dict[Tuple[str, str], str] = {}

    def relate(self, kind: str, target: str) -> str:
        key = (kind, target)
        if key not in self._known:
            self._known[key] = f"rId{len(self._known) + 1}"
            self.relations.append((self._known[key], kind, target))
        return self._known[key]

    def image(self, data: bytes, ext: str) -> str:
        return self.relate("image", self.package.media(data, ext))

    def link(self, url: str) -> str:
        return self.relate("hyperlink", url)


class Package:
    """Collects the parts and writes the .docx file."""

    def __init__(self, title: str = "", language: str = ""):
        self.title = title
        self.language = language
        self._media: Dict[str, Tuple[str, bytes]] = {}  # digest -> name, data
        self._xml: Dict[str, Tuple[Part, str, str]] = {}  # name -> part, xml, content type
        self.document = Part(self, "document")
        self.document.relate("styles", "styles.xml")
        self.document.relate("settings", "settings.xml")

    def media(self, data: bytes, ext: str) -> str:
        """Stores a picture once, however often it is used."""
        digest = hashlib.sha1(data).hexdigest()
        if digest not in self._media:
            ext = "jpeg" if ext.lower().lstrip(".") in ("jpg", "jpeg") else "png"
            self._media[digest] = (f"media/image{len(self._media) + 1}.{ext}", data)
        return self._media[digest][0]

    def new_part(self, kind: str) -> Part:
        """A header or footer part, filled later with set_xml."""
        count = sum(1 for name in self._xml if name.startswith(kind)) + 1
        part = Part(self, f"{kind}{count}")
        self._xml[part.name] = (part, "", "")
        return part

    def set_xml(self, part: Part, content: str) -> str:
        """Stores a header or footer and returns its relation id in the document."""
        kind = part.name.rstrip("0123456789")
        root = "w:hdr" if kind == "header" else "w:ftr"
        self._xml[part.name] = (part, f"{_HEAD}<{root} {NAMESPACES}>{content}</{root}>", kind)
        return self.document.relate(kind, f"{part.name}.xml")

    def save(self, path: str, body: str) -> None:
        parts = [(self.document, f"{_HEAD}<w:document {NAMESPACES}><w:body>{body}</w:body></w:document>", "document.main")]
        parts += list(self._xml.values())
        lang = f'<w:lang w:val="{attribute(self.language)}"/>' if self.language else ""

        types = "".join(f'<Default Extension="{ext}" ContentType="{mime}"/>' for ext, mime in _MIME.items())
        overrides = "".join(
            f'<Override PartName="/word/{part.name}.xml" ContentType="{_CONTENT}{kind}+xml"/>' for part, _, kind in parts
        )
        content_types = (
            f'{_HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            f'<Default Extension="xml" ContentType="application/xml"/>{types}{overrides}'
            f'<Override PartName="/word/styles.xml" ContentType="{_CONTENT}styles+xml"/>'
            f'<Override PartName="/word/settings.xml" ContentType="{_CONTENT}settings+xml"/>'
            '<Override PartName="/docProps/core.xml" '
            'ContentType="application/vnd.openxmlformats-package.core-properties+xml"/></Types>'
        )
        root_relations = (
            f'{_HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f'<Relationship Id="rId1" Type="{_REL}officeDocument" Target="word/document.xml"/>'
            '<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/'
            'core-properties" Target="docProps/core.xml"/></Relationships>'
        )
        now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        core = (
            f'{_HEAD}<cp:coreProperties '
            'xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" '
            'xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" '
            f'xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><dc:title>{text(self.title)}</dc:title>'
            f'<dcterms:created xsi:type="dcterms:W3CDTF">{now}</dcterms:created>'
            f'<dcterms:modified xsi:type="dcterms:W3CDTF">{now}</dcterms:modified></cp:coreProperties>'
        )
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("[Content_Types].xml", content_types)
            z.writestr("_rels/.rels", root_relations)
            z.writestr("docProps/core.xml", core)
            z.writestr("word/styles.xml", _HEAD + _STYLES.format(lang=lang))
            z.writestr("word/settings.xml", _HEAD + _SETTINGS)
            for part, xml, _ in parts:
                z.writestr(f"word/{part.name}.xml", xml)
                if part.relations:
                    z.writestr(f"word/_rels/{part.name}.xml.rels", _relations(part))
            for name, data in self._media.values():
                z.writestr(f"word/{name}", data, zipfile.ZIP_STORED)


def _relations(part: Part) -> str:
    entries = "".join(
        f'<Relationship Id="{id_}" Type="{_REL}{kind}" Target="{attribute(target)}"'
        + (' TargetMode="External"/>' if kind == "hyperlink" else "/>")
        for id_, kind, target in part.relations
    )
    return f'{_HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{entries}</Relationships>'
