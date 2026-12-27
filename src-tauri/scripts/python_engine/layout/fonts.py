"""Standard fonts: which family replaces a PDF font (F1-F3) and how a line keeps its width (F4)."""

import os
import re
from collections import Counter, defaultdict
from functools import lru_cache
from itertools import accumulate
from typing import Dict, List, NamedTuple, Optional, Tuple

import pymupdf

SANS = "Arial"
SERIF = "Times New Roman"
MONO = "Courier New"

# ascent and descent of the standard fonts, relative to the size
ASCENT = {SANS: 0.905, SERIF: 0.891, MONO: 0.833}
DESCENT = {SANS: 0.212, SERIF: 0.216, MONO: 0.300}

_FILES = {SANS: "arial", SERIF: "times", MONO: "cour"}
_BUILTIN = {SANS: "he", SERIF: "ti", MONO: "co"}

_MONO_NAMES = re.compile(
    r"courier|consol|mono|menlo|typewriter|cmtt|sfmono|fixed|inconsolata|lettergothic|ocr", re.I)
_SANS_NAMES = re.compile(
    r"arial|helvet|clean|grotes[kq]|neue|calibri|carlito|verdana|tahoma|segoe|sans|roboto|lato|inter\b|inter-|gothic|"
    r"univers|frutiger|futura|avenir|myriad|trebuchet|dejavu|noto|ubuntu|montserrat|poppins|raleway|"
    r"nunito|oswald|franklin|gill|optima|candara|corbel|aptos|dinpro|\bdin|cmss|sfss|swiss|geneva|"
    r"lucida|bahnschrift|impact|figtree|rubik|barlow|quicksand|worksans|manrope|circular|proxima", re.I)
_SERIF_NAMES = re.compile(
    r"times|serif|roman|georgia|garamond|cambria|palatino|bookman|book ?antiqua|minion|century|"
    r"schoolbook|caslon|baskerville|bodoni|didot|constantia|merriweather|playfair|lora|tinos|"
    r"liberation ?serif|cmr|cmbx|cmti|cmsl|cmb|cmcsc|lmroman|sfrm|sfbx|nimbusrom|utopia|charter|"
    r"mathtime|stix|goudy|rockwell|slab|crimson|spectral|perpetua|sabon", re.I)
_BOLD_NAMES = re.compile(r"bold|black|heavy|demi|[-,]bd|bdit|cmbx|sfbx|extrabd|[-_]w[789]00", re.I)
_ITALIC_NAMES = re.compile(r"ital|obli|slanted|kursiv|[-,]it\b|bdit|cmti|cmsl|sfti", re.I)


@lru_cache(maxsize=None)
def _font(family: str, bold: bool, italic: bool) -> pymupdf.Font:
    suffix = {(0, 0): "", (1, 0): "bd", (0, 1): "i", (1, 1): "bi"}[(int(bold), int(italic))]
    folder = os.path.join(os.environ.get("WINDIR", "C:/Windows"), "Fonts")
    path = os.path.join(folder, _FILES[family] + suffix + ".ttf")
    try:
        if os.path.exists(path):
            return pymupdf.Font(fontfile=path)
    except Exception:
        pass
    # the built-in fonts have the same widths for Latin letters
    code = {(0, 0): "", (1, 0): "bo", (0, 1): "it", (1, 1): "bi"}[(int(bold), int(italic))]
    names = {"he": "helv", "ti": "tiro", "co": "cour"}
    base = _BUILTIN[family]
    return pymupdf.Font(names[base] if not code else base + code)


@lru_cache(maxsize=65536)
def advance(char: str, family: str, bold: bool, italic: bool) -> Optional[float]:
    """Width of a character relative to the size, None when the font does not have it."""
    code = ord(char)
    if char in "\u00a0\u2009\u200a\u202f\t":
        code = 32
    elif char == "\u00ad":
        code = 45
    font = _font(family, bold, italic)
    if not font.has_glyph(code):
        return None
    return font.glyph_advance(code)


def text_width(text: str, font: str, size: float, bold: bool = False, italic: bool = False,
               spacing: float = 0.0, scale: float = 1.0) -> float:
    """Width of a text in one of the standard fonts, as Word sets it."""
    width = 0.0
    for char in text:
        value = advance(char, font, bold, italic)
        width += value if value is not None else fallback_advance(char)
    return width * size * scale + spacing * len(text)


def fallback_advance(char: str) -> float:
    """Guess for a character that another font has to draw."""
    code = ord(char)
    if 0x0300 <= code <= 0x036F or 0x200B <= code <= 0x200F:
        return 0.0
    return 1.0 if code >= 0x2E80 else 0.6


class Face(NamedTuple):
    family: str
    bold: bool
    italic: bool


def clean_name(name: str) -> str:
    return re.sub(r"^[A-Z]{6}\+", "", name or "")


def is_nameless(name: str) -> bool:
    """A Type3 or generated name that says nothing about the look."""
    name = clean_name(name)
    return not name or name.startswith("Type3") or bool(re.fullmatch(r"[A-Z]{0,3}\d+|Unnamed.*", name))


def _family_by_name(name: str) -> Optional[str]:
    if _MONO_NAMES.search(name):
        return MONO
    if _SANS_NAMES.search(name):
        return SANS
    if _SERIF_NAMES.search(name):
        return SERIF
    return None


def _family_by_width(widths: Dict[str, float], serif_flag: bool = False) -> Optional[str]:
    """Compare the relative letter widths with the standard fonts.

    serif_flag: the PDF says serif, which is often wrong; then Arial has to be the nearer one.
    """
    letters = {c: w for c, w in widths.items() if c.isalnum() and w > 0}
    if len(letters) < 8:
        return None
    values = list(letters.values())
    mean = sum(values) / len(values)
    if max(values) - min(values) < 0.04 * mean:
        return MONO
    errors = {}
    for family in (SANS, SERIF):
        best = None
        for bold in (False, True):
            pairs = [(w, advance(c, family, bold, False)) for c, w in letters.items()]
            pairs = [(w, a) for w, a in pairs if a]
            if len(pairs) < 8:
                return None
            ratio = sum(w for w, _ in pairs) / sum(a for _, a in pairs)
            error = sum(abs(w - a * ratio) for w, a in pairs) / len(pairs)
            best = error if best is None else min(best, error)
        errors[family] = best
    # Arial unless Times is clearly nearer
    return SERIF if errors[SERIF] < (1.05 if serif_flag else 0.7) * errors[SANS] else SANS


class FontBook:
    """Collects what the pages show about their fonts, then decides once per font."""

    def __init__(self) -> None:
        self.flags: Dict[str, Counter] = defaultdict(Counter)
        self.widths: Dict[str, Dict[str, float]] = defaultdict(dict)
        self.looks: Dict[str, Tuple[bool, bool]] = {}  # measured bold and italic of nameless fonts
        self.partners: Dict[str, str] = {}  # nameless fonts with too few letters: the font beside them
        self._faces: Dict[str, Face] = {}

    def add(self, name: str, flags: int, char: str, width: float) -> None:
        self.widths[name].setdefault(char, width)

    def _is_unclear(self, name: str) -> bool:
        """Fonts whose name does not tell whether they are bold; serif names are reliable."""
        if is_nameless(name):
            return True
        if clean_name(name).startswith(("Arial", "Helvetica", "Courier")):
            return False
        face = self.face(name)
        return face.family == SANS and not face.bold

    def measure_looks(self, page: pymupdf.Page, pieces: list) -> None:
        """Fonts without a name: stem width and slant are read from the painted letters (F3)."""
        samples: Dict[str, list] = {}
        for piece in pieces:
            glyphs = [g for g in piece.glyphs if g.char.isalpha()]
            names = {g.style.font for g in glyphs}
            for name in names:
                if name in self.looks or not self._is_unclear(name):
                    continue
                own = [g for g in glyphs if g.style.font == name]
                if len(own) > len(samples.get(name, ())):
                    samples[name] = own
        for name, glyphs in samples.items():
            glyphs = glyphs[:30]
            size, base = glyphs[0].style.size, glyphs[0].y
            box = pymupdf.Rect(glyphs[0].x0, base - 0.8 * size, glyphs[-1].x1, base + 0.05 * size)
            zoom = _LOOK_PIXELS / size
            pixmap = page.get_pixmap(matrix=pymupdf.Matrix(zoom, zoom), clip=box, colorspace="gray")
            look = _read_look(pixmap)
            if look and len(glyphs) >= 3:
                stem, italic = look
                serif = _family_by_width(self.widths[name]) == SERIF
                self.looks[name] = stem > (0.125 if serif else 0.112), italic
                self._faces.pop(name, None)
        # fonts without a name are often cut into several, the rare letters in one of their own
        for piece in pieces:
            names = Counter(g.style.font for g in piece.glyphs if g.char != " ")
            known = [n for n, _ in names.most_common() if n in self.looks and is_nameless(n)]
            for name in names:
                if known and name not in self.looks and is_nameless(name):
                    self.partners.setdefault(name, known[0])
                    self._faces.pop(name, None)

    def face(self, name: str) -> Face:
        found = self._faces.get(name)
        if found is None:
            found = self._faces[name] = self._decide(name)
        return found

    def _decide(self, name: str) -> Face:
        if name in self.partners and name not in self.looks:
            return self.face(self.partners[name])
        flags = self.flags[name].most_common(1)[0][0] if self.flags[name] else 0
        plain = clean_name(name)
        nameless = is_nameless(name)
        family = None if nameless else _family_by_name(plain)
        if family is None:
            if flags & pymupdf.TEXT_FONT_MONOSPACED:
                family = MONO
            else:
                serif = bool(flags & pymupdf.TEXT_FONT_SERIFED)
                family = _family_by_width(self.widths[name], serif) or (SERIF if serif else SANS)
        bold = bool(flags & pymupdf.TEXT_FONT_BOLD)
        italic = bool(flags & pymupdf.TEXT_FONT_ITALIC)
        if nameless:
            seen = self.looks.get(name, (False, False))
            bold, italic = bold or seen[0], italic or seen[1]
        else:
            bold = bold or bool(_BOLD_NAMES.search(plain)) or self.looks.get(name, (False,))[0]
            italic = italic or bool(_ITALIC_NAMES.search(plain))
        return Face(family, bold, italic)


_LOOK_PIXELS = 120


def _read_look(pixmap: pymupdf.Pixmap) -> Optional[Tuple[float, bool]]:
    """Stem width relative to the size, and whether a painted line is slanted."""
    if pixmap.width < 20 or pixmap.height < 20:
        return None
    samples, stride = pixmap.samples, pixmap.stride
    rows = [samples[y * stride:y * stride + pixmap.width] for y in range(pixmap.height)]
    outer = sorted(rows[0] + rows[-1])
    paper = outer[len(outer) // 2]
    strongest = max(abs(value - paper) for value in set(samples))
    if strongest < 40:
        return None
    dark = bytes(1 if abs(value - paper) > strongest / 2 else 0 for value in range(256))
    # dark runs along the rows: mostly stems cut across
    runs = [(y, run.start(), run.end()) for y, row in enumerate(rows)
            for run in re.finditer(b"\x01+", row.translate(dark))]
    lengths = sorted(end - start for _, start, end in runs if end - start > 2)
    if len(runs) < 30 or not lengths:
        return None
    stem = lengths[len(lengths) // 2] / _LOOK_PIXELS

    def sharpness(shear: float) -> int:
        """High when the stems stand upright after shearing."""
        steps = [0] * (pixmap.width + int(pixmap.height * shear) + 3)
        for y, start, end in runs:
            moved = round(y * shear)
            steps[start + moved] += 1
            steps[end + moved] -= 1
        return sum(count * count for count in accumulate(steps))

    upright = sharpness(0.0)
    slanted = max(sharpness(s) for s in (0.16, 0.2, 0.25))
    return stem, slanted > 1.12 * upright


def round_size(size: float) -> float:
    return max(1.0, round(size * 2) / 2)


class Fit(NamedTuple):
    size: float
    spacing: float
    scale: float
    spacing_only: float


MAX_SPACING = 0.04
MIN_SCALE, MAX_SCALE = 0.80, 1.15


def fit_width(text: str, face: Face, size: float, target: float, tracking: float = 0.0,
              pdf_widths: Optional[Dict[str, float]] = None) -> Fit:
    """Size, spacing and scale that give the text its original width (F4).

    tracking: letter spacing the PDF itself has; it is allowed on top of the normal limit.
    """
    size = round_size(size)
    count = len(text)
    if not count or target <= 0:
        return Fit(size, 0.0, 1.0, 0.0)

    def natural(at: float) -> float:
        return text_width(text, face.family, at, face.bold, face.italic)

    width = natural(size)
    if width <= 0:
        return Fit(size, 0.0, 1.0, 0.0)
    low, high = -MAX_SPACING * size, MAX_SPACING * size
    if tracking > 0:
        high += tracking * 1.3
    elif tracking < 0:
        low += tracking
    only = (target - width) / count
    if low <= only <= high:
        return Fit(size, _step(only), 1.0, round(only, 2))

    while size > 1.0 and natural(size) * MIN_SCALE + low * count > target:
        size -= 0.5
    width = natural(size)
    limit = low if target < width else high
    # the scale takes what a comfortable spacing cannot
    scale = min(MAX_SCALE, max(MIN_SCALE, round((target - limit * 0.25 * count) / width, 2)))
    spacing = min(high, max(low, (target - width * scale) / count))
    return Fit(size, _step(spacing), scale, round((target - width) / count, 2))


def _step(value: float) -> float:
    """Word stores spacing in steps of 0.05 pt."""
    return round(round(value / 0.05) * 0.05, 2)
