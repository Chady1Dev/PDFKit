//! System TrueType font access: parsing, subsetting, PDF embedding, and text
//! measurement. Everything is pure Rust and offline; no font is bundled.

use crate::error::PdfError;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::sync::OnceLock;

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = data.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_i16(data: &[u8], offset: usize) -> Option<i16> {
    read_u16(data, offset).map(|v| v as i16)
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = data.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn find_table<'a>(ttf: &'a [u8], tag: &[u8; 4]) -> Option<&'a [u8]> {
    let num_tables = read_u16(ttf, 4)? as usize;
    for i in 0..num_tables {
        let entry = ttf.get(12 + i * 16..28 + i * 16)?;
        if &entry[..4] == tag {
            let offset = read_u32(entry, 8)? as usize;
            let length = read_u32(entry, 12)? as usize;
            return ttf.get(offset..offset.checked_add(length)?);
        }
    }
    None
}

#[derive(Clone)]
struct CmapFormat4 {
    seg_count: usize,
    end_codes: Vec<u16>,
    start_codes: Vec<u16>,
    id_deltas: Vec<i16>,
    id_range_offsets: Vec<u16>,
    id_range_offsets_base: usize,
    subtable_data: Vec<u8>,
}

impl CmapFormat4 {
    fn parse(subtable: &[u8]) -> Option<Self> {
        if read_u16(subtable, 0)? != 4 {
            return None;
        }
        let seg_count = read_u16(subtable, 6)? as usize / 2;
        if seg_count == 0 {
            return None;
        }

        let read_array = |base: usize| -> Option<Vec<u16>> {
            (0..seg_count)
                .map(|i| read_u16(subtable, base + i * 2))
                .collect()
        };
        let id_range_offsets_base = 16 + seg_count * 6;

        Some(Self {
            seg_count,
            end_codes: read_array(14)?,
            start_codes: read_array(16 + seg_count * 2)?,
            id_deltas: read_array(16 + seg_count * 4)?
                .into_iter()
                .map(|v| v as i16)
                .collect(),
            id_range_offsets: read_array(id_range_offsets_base)?,
            id_range_offsets_base,
            subtable_data: subtable.to_vec(),
        })
    }

    fn char_to_gid(&self, c: char) -> u16 {
        let Ok(code) = u16::try_from(c as u32) else {
            return 0;
        };
        let Some(i) = (0..self.seg_count).find(|&i| self.end_codes[i] >= code) else {
            return 0;
        };
        if self.start_codes[i] > code {
            return 0;
        }
        let delta = self.id_deltas[i] as u16;
        let range_offset = self.id_range_offsets[i];
        if range_offset == 0 {
            return code.wrapping_add(delta);
        }
        let offset = self.id_range_offsets_base
            + i * 2
            + range_offset as usize
            + (code - self.start_codes[i]) as usize * 2;
        match read_u16(&self.subtable_data, offset) {
            Some(gid) if gid != 0 => gid.wrapping_add(delta),
            _ => 0,
        }
    }
}

/// Horizontal pair adjustments of a classic `kern` table (format 0).
fn parse_kerning(kern: &[u8]) -> HashMap<(u16, u16), i16> {
    let mut pairs = HashMap::new();
    if read_u16(kern, 0) != Some(0) {
        return pairs;
    }
    let mut offset = 4;
    for _ in 0..read_u16(kern, 2).unwrap_or(0) {
        let (Some(length), Some(coverage)) =
            (read_u16(kern, offset + 2), read_u16(kern, offset + 4))
        else {
            break;
        };
        // Format 0, horizontal, not "minimum" and not cross-stream.
        if coverage & 0xFF07 == 0x0001 {
            for i in 0..read_u16(kern, offset + 6).unwrap_or(0) as usize {
                let pair = offset + 14 + i * 6;
                let (Some(left), Some(right), Some(value)) = (
                    read_u16(kern, pair),
                    read_u16(kern, pair + 2),
                    read_i16(kern, pair + 4),
                ) else {
                    break;
                };
                pairs.insert((left, right), value);
            }
        }
        offset += length as usize;
    }
    pairs
}

/// PostScript name from the `name` table, e.g. `ArialMT`.
fn postscript_name(name: &[u8]) -> Option<String> {
    let storage = read_u16(name, 4)? as usize;
    for i in 0..read_u16(name, 2)? as usize {
        let record = 6 + i * 12;
        if read_u16(name, record)? != 3 || read_u16(name, record + 6)? != 6 {
            continue;
        }
        let length = read_u16(name, record + 8)? as usize;
        let start = storage + read_u16(name, record + 10)? as usize;
        let text: String = name
            .get(start..start + length)?
            .chunks_exact(2)
            .map(|pair| pair[1] as char)
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect();
        return (!text.is_empty()).then_some(text);
    }
    None
}

/// A parsed TrueType font together with its complete file bytes.
pub struct TrueTypeInfo {
    pub font_bytes: Vec<u8>,
    pub name: String,
    pub units_per_em: u16,
    pub ascent: i16,
    pub descent: i16,
    pub cap_height: i16,
    /// Distance from the top of the em box to the baseline, in em units
    /// (0..1). Browsers use exactly this for the canvas "top" baseline.
    em_ascent: f64,
    bbox: [i16; 4],
    num_hmetrics: usize,
    hmtx_data: Vec<u8>,
    kerning: HashMap<(u16, u16), i16>,
    cmap4: CmapFormat4,
}

impl TrueTypeInfo {
    pub fn parse(bytes: Vec<u8>) -> Option<Self> {
        // Only fonts with TrueType outlines can be embedded as FontFile2.
        find_table(&bytes, b"glyf")?;
        find_table(&bytes, b"loca")?;

        let head = find_table(&bytes, b"head")?;
        let units_per_em = read_u16(head, 18).filter(|v| *v > 0).unwrap_or(2048);
        let bbox = [
            read_i16(head, 36).unwrap_or(-665),
            read_i16(head, 38).unwrap_or(-325),
            read_i16(head, 40).unwrap_or(2000),
            read_i16(head, 42).unwrap_or(1006),
        ];

        let hhea = find_table(&bytes, b"hhea")?;
        let ascent = read_i16(hhea, 4).unwrap_or(1854);
        let descent = read_i16(hhea, 6).unwrap_or(-434);
        let num_hmetrics = read_u16(hhea, 34).unwrap_or(0) as usize;

        let os2 = find_table(&bytes, b"OS/2").unwrap_or(&[]);
        let cap_height = read_i16(os2, 88).filter(|v| *v > 0).unwrap_or(716);
        let typo = (
            read_i16(os2, 68).unwrap_or(0),
            read_i16(os2, 70).unwrap_or(0),
        );
        let (top, bottom) = if typo.0 > 0 { typo } else { (ascent, descent) };
        let height = f64::from(top) - f64::from(bottom);
        let em_ascent = if height > 0.0 {
            f64::from(top) / height
        } else {
            0.8
        };

        let hmtx_data = find_table(&bytes, b"hmtx")?.to_vec();
        let name = find_table(&bytes, b"name")
            .and_then(postscript_name)
            .unwrap_or_else(|| "Arial".to_string());

        let cmap = find_table(&bytes, b"cmap")?;
        let mut cmap4 = None;
        for i in 0..read_u16(cmap, 2)? as usize {
            let record = 4 + i * 8;
            let is_windows_bmp = read_u16(cmap, record)? == 3 && read_u16(cmap, record + 2)? == 1;
            let offset = read_u32(cmap, record + 4)? as usize;
            if cmap4.is_some() && !is_windows_bmp {
                continue;
            }
            if let Some(parsed) = cmap.get(offset..).and_then(CmapFormat4::parse) {
                cmap4 = Some(parsed);
                if is_windows_bmp {
                    break;
                }
            }
        }

        let cmap4 = cmap4?;
        // Browsers shape word by word, so pairs with a space are never kerned.
        let space = cmap4.char_to_gid(' ');
        let mut kerning = find_table(&bytes, b"kern")
            .map(parse_kerning)
            .unwrap_or_default();
        kerning.retain(|(left, right), _| *left != space && *right != space);

        Some(Self {
            name,
            units_per_em,
            ascent,
            descent,
            cap_height,
            em_ascent,
            bbox,
            num_hmetrics,
            hmtx_data,
            kerning,
            cmap4,
            font_bytes: bytes,
        })
    }

    pub fn char_to_gid(&self, c: char) -> u16 {
        self.cmap4.char_to_gid(c)
    }

    /// Advance width in font units.
    fn advance(&self, gid: u16) -> f64 {
        let last = self.num_hmetrics.saturating_sub(1);
        let index = (gid as usize).min(last);
        read_u16(&self.hmtx_data, index * 4)
            .map(f64::from)
            .unwrap_or_else(|| f64::from(self.units_per_em))
    }

    /// Advance width in PDF glyph space (1/1000 em).
    pub fn gid_width(&self, gid: u16) -> f64 {
        self.advance(gid) * 1000.0 / f64::from(self.units_per_em)
    }

    /// Glyph ids of `text`, two big-endian bytes each, as a hex string body.
    pub fn glyph_hex(&self, text: &str) -> String {
        text.chars()
            .map(|c| format!("{:04X}", self.char_to_gid(c)))
            .collect()
    }

    /// Kerning between two glyphs in 1/1000 em (negative = closer).
    fn kern(&self, left: u16, right: u16) -> f64 {
        let value = self.kerning.get(&(left, right)).copied().unwrap_or(0);
        f64::from(value) * 1000.0 / f64::from(self.units_per_em)
    }

    /// Text-showing operator for `text` (`Tj`, or `TJ` when pairs are kerned).
    pub fn show_text(&self, text: &str) -> String {
        let mut parts = String::new();
        let mut kerned = false;
        let mut previous = None;
        for c in text.chars() {
            let gid = self.char_to_gid(c);
            let kern = previous.map_or(0.0, |left| self.kern(left, gid));
            if kern != 0.0 {
                kerned = true;
                parts.push_str(&format!("> {:.1} <", -kern));
            }
            parts.push_str(&format!("{gid:04X}"));
            previous = Some(gid);
        }
        if kerned {
            format!("[<{parts}>] TJ")
        } else {
            format!("<{parts}> Tj")
        }
    }

    /// Width of `text` as drawn by [`TrueTypeInfo::show_text`].
    pub fn text_width(&self, text: &str, font_size: f64) -> f64 {
        let mut previous = None;
        let mut width = 0.0;
        for c in text.chars() {
            let gid = self.char_to_gid(c);
            width += self.gid_width(gid) + previous.map_or(0.0, |left| self.kern(left, gid));
            previous = Some(gid);
        }
        width * font_size / 1000.0
    }

    /// Distance from the top of a text line box to its baseline.
    pub fn baseline_offset(&self, font_size: f64) -> f64 {
        self.em_ascent * font_size
    }

    pub fn cap_height(&self, font_size: f64) -> f64 {
        f64::from(self.cap_height) * font_size / f64::from(self.units_per_em)
    }
}

/// Glyph ids referenced by a composite glyph description.
fn composite_components(glyph: &[u8]) -> Vec<u16> {
    const ARGS_ARE_WORDS: u16 = 0x0001;
    const HAS_SCALE: u16 = 0x0008;
    const MORE_COMPONENTS: u16 = 0x0020;
    const HAS_XY_SCALE: u16 = 0x0040;
    const HAS_2X2: u16 = 0x0080;

    let mut components = Vec::new();
    if read_i16(glyph, 0).map_or(true, |contours| contours >= 0) {
        return components;
    }
    let mut offset = 10;
    while let (Some(flags), Some(gid)) = (read_u16(glyph, offset), read_u16(glyph, offset + 2)) {
        components.push(gid);
        offset += 4 + if flags & ARGS_ARE_WORDS != 0 { 4 } else { 2 };
        offset += match flags {
            f if f & HAS_SCALE != 0 => 2,
            f if f & HAS_XY_SCALE != 0 => 4,
            f if f & HAS_2X2 != 0 => 8,
            _ => 0,
        };
        if flags & MORE_COMPONENTS == 0 {
            break;
        }
    }
    components
}

/// TrueType table checksum: wrapping sum of big-endian words, zero padded.
fn checksum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// Builds a font file that only contains the outlines of `gids` (plus
/// `.notdef` and composite parts). Glyph ids are retained, so existing glyph
/// strings stay valid: unused glyphs simply become empty, and everything past
/// the highest used id is cut off. Tables a CIDFontType2 does not need are
/// dropped. Returns `None` when the font is damaged.
pub fn subset_truetype(font: &[u8], gids: &BTreeSet<u16>) -> Option<Vec<u8>> {
    let glyf = find_table(font, b"glyf")?;
    let loca = find_table(font, b"loca")?;
    let mut head = find_table(font, b"head")?.to_vec();
    let mut maxp = find_table(font, b"maxp")?.to_vec();
    let mut hhea = find_table(font, b"hhea")?.to_vec();
    let hmtx = find_table(font, b"hmtx")?;
    if head.len() < 54 || maxp.len() < 6 || hhea.len() < 36 {
        return None;
    }

    let long_offsets = read_i16(&head, 50)? != 0;
    let num_glyphs = read_u16(&maxp, 4)?;
    let glyph = |gid: u16| -> Option<&[u8]> {
        let index = gid as usize;
        let (start, end) = if long_offsets {
            (
                read_u32(loca, index * 4)? as usize,
                read_u32(loca, index * 4 + 4)? as usize,
            )
        } else {
            (
                read_u16(loca, index * 2)? as usize * 2,
                read_u16(loca, index * 2 + 2)? as usize * 2,
            )
        };
        glyf.get(start..end)
    };

    let mut keep = BTreeSet::from([0u16]);
    let mut pending: Vec<u16> = gids.iter().copied().filter(|g| *g < num_glyphs).collect();
    while let Some(gid) = pending.pop() {
        if keep.insert(gid) {
            let parts = composite_components(glyph(gid)?);
            pending.extend(parts.into_iter().filter(|g| *g < num_glyphs));
        }
    }
    let count = *keep.last()? as usize + 1;

    let mut new_glyf = Vec::new();
    let mut new_loca = Vec::with_capacity((count + 1) * 4);
    for gid in 0..count as u16 {
        new_loca.extend((new_glyf.len() as u32).to_be_bytes());
        if keep.contains(&gid) {
            new_glyf.extend_from_slice(glyph(gid)?);
            new_glyf.resize(new_glyf.len().next_multiple_of(4), 0);
        }
    }
    new_loca.extend((new_glyf.len() as u32).to_be_bytes());

    // Metrics keep their layout; unused advances are zeroed to compress well.
    let metrics = read_u16(&hhea, 34)? as usize;
    let long_metrics = metrics.min(count);
    let mut new_hmtx = hmtx
        .get(..long_metrics * 4 + (count - long_metrics) * 2)?
        .to_vec();
    for gid in 0..long_metrics {
        // The last long metric also serves every glyph after it.
        if gid + 1 < long_metrics && !keep.contains(&(gid as u16)) {
            new_hmtx[gid * 4..gid * 4 + 4].fill(0);
        }
    }

    head[8..12].fill(0); // checkSumAdjustment, patched below
    head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca offsets
    maxp[4..6].copy_from_slice(&(count as u16).to_be_bytes());
    hhea[34..36].copy_from_slice(&(long_metrics as u16).to_be_bytes());

    let copied = |tag: &[u8; 4]| find_table(font, tag).map(<[u8]>::to_vec);
    // Table directory entries must be sorted by tag.
    let tables: Vec<(&[u8; 4], Vec<u8>)> = [
        (b"cvt ", copied(b"cvt ")),
        (b"fpgm", copied(b"fpgm")),
        (b"glyf", Some(new_glyf)),
        (b"head", Some(head)),
        (b"hhea", Some(hhea)),
        (b"hmtx", Some(new_hmtx)),
        (b"loca", Some(new_loca)),
        (b"maxp", Some(maxp)),
        (b"prep", copied(b"prep")),
    ]
    .into_iter()
    .filter_map(|(tag, data)| Some((tag, data?)))
    .collect();

    let table_count = tables.len() as u16;
    let entry_selector = table_count.ilog2() as u16;
    let search_range = 16 << entry_selector;
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    for value in [
        table_count,
        search_range,
        entry_selector,
        table_count * 16 - search_range,
    ] {
        out.extend(value.to_be_bytes());
    }

    let mut offset = 12 + tables.len() * 16;
    let mut head_offset = 0;
    for (tag, data) in &tables {
        if *tag == b"head" {
            head_offset = offset;
        }
        out.extend_from_slice(*tag);
        out.extend(checksum(data).to_be_bytes());
        out.extend((offset as u32).to_be_bytes());
        out.extend((data.len() as u32).to_be_bytes());
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }

    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&out));
    out[head_offset + 8..head_offset + 12].copy_from_slice(&adjustment.to_be_bytes());
    Some(out)
}

/// Loads the first usable sans-serif system font from disk.
fn load_system_truetype_font() -> Option<TrueTypeInfo> {
    let candidate_paths = [
        // Windows
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\calibri.ttf",
        // Linux
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSans.ttf",
        // macOS
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ];
    candidate_paths
        .iter()
        .find_map(|path| TrueTypeInfo::parse(std::fs::read(path).ok()?))
}

/// The system font used for Unicode text, read from disk once per run.
pub fn system_font() -> Option<&'static TrueTypeInfo> {
    static FONT: OnceLock<Option<TrueTypeInfo>> = OnceLock::new();
    FONT.get_or_init(load_system_truetype_font).as_ref()
}

/// Six-letter subset tag derived from the glyph set, so different subsets of
/// one font in the same file carry different names as the PDF spec requires.
fn subset_tag(gids: &BTreeSet<u16>) -> String {
    let mut hash = gids.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, gid| {
        (hash ^ u64::from(*gid)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    (0..6)
        .map(|_| {
            let letter = (b'A' + (hash % 26) as u8) as char;
            hash /= 26;
            letter
        })
        .collect()
}

fn width_object(width: f64) -> Object {
    if width.fract() == 0.0 {
        Object::Integer(width as i64)
    } else {
        Object::Real(width as f32)
    }
}

/// Embeds the glyphs of `chars` as a Type0 / Identity-H font with a ToUnicode
/// map, so the text renders everywhere and stays searchable and copyable.
/// Text is then written as glyph ids, see [`TrueTypeInfo::show_text`].
pub fn embed_unicode_font(
    doc: &mut Document,
    font: &TrueTypeInfo,
    chars: &BTreeSet<char>,
) -> Result<ObjectId, PdfError> {
    let mut gid_map: BTreeMap<u16, char> = BTreeMap::new();
    for c in chars {
        let gid = font.char_to_gid(*c);
        if gid != 0 {
            gid_map.entry(gid).or_insert(*c);
        }
    }
    let gids: BTreeSet<u16> = gid_map.keys().copied().collect();

    // 1. Font program: the subset, or the whole file if subsetting fails.
    let subset = subset_truetype(&font.font_bytes, &gids);
    let base_font = match subset {
        Some(_) => format!("{}+{}", subset_tag(&gids), font.name),
        None => font.name.clone(),
    };
    let program = subset.as_deref().unwrap_or(&font.font_bytes);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(program)?;
    let font_file_id = doc.add_object(Stream::new(
        Dictionary::from_iter(vec![
            ("Length1", Object::Integer(program.len() as i64)),
            ("Filter", Object::Name(b"FlateDecode".to_vec())),
        ]),
        encoder.finish()?,
    ));

    // 2. Font descriptor
    let scaled = |v: i16| Object::Integer(i64::from(v) * 1000 / i64::from(font.units_per_em));
    let base_name = Object::Name(base_font.into_bytes());
    let descriptor_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"FontDescriptor".to_vec())),
        ("FontName", base_name.clone()),
        ("Flags", Object::Integer(32)),
        (
            "FontBBox",
            Object::Array(font.bbox.iter().map(|v| scaled(*v)).collect()),
        ),
        ("ItalicAngle", Object::Integer(0)),
        ("Ascent", scaled(font.ascent)),
        ("Descent", scaled(font.descent)),
        ("CapHeight", scaled(font.cap_height)),
        ("StemV", Object::Integer(80)),
        ("FontFile2", Object::Reference(font_file_id)),
    ]));

    // 3. Widths of the used glyphs, grouped into consecutive runs
    let mut widths: Vec<Object> = Vec::new();
    let mut run: Vec<Object> = Vec::new();
    let mut previous = None;
    for gid in &gids {
        if previous.is_some_and(|p: u16| p + 1 != *gid) {
            widths.push(Object::Array(std::mem::take(&mut run)));
        }
        if run.is_empty() {
            widths.push(Object::Integer(i64::from(*gid)));
        }
        run.push(width_object(font.gid_width(*gid)));
        previous = Some(*gid);
    }
    if !run.is_empty() {
        widths.push(Object::Array(run));
    }

    // 4. Descendant CIDFont
    let cid_font_id = doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Font".to_vec())),
        ("Subtype", Object::Name(b"CIDFontType2".to_vec())),
        ("BaseFont", base_name.clone()),
        (
            "CIDSystemInfo",
            Object::Dictionary(Dictionary::from_iter(vec![
                ("Registry", Object::string_literal("Adobe")),
                ("Ordering", Object::string_literal("Identity")),
                ("Supplement", Object::Integer(0)),
            ])),
        ),
        ("FontDescriptor", Object::Reference(descriptor_id)),
        ("CIDToGIDMap", Object::Name(b"Identity".to_vec())),
        ("DW", Object::Integer(1000)),
        ("W", Object::Array(widths)),
    ]));

    // 5. ToUnicode CMap
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Custom-ToUnicode def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    let entries: Vec<(u16, char)> = gid_map.into_iter().collect();
    for chunk in entries.chunks(100) {
        cmap.push_str(&format!("{} beginbfchar\n", chunk.len()));
        for (gid, c) in chunk {
            cmap.push_str(&format!("<{:04X}> <{:04X}>\n", gid, *c as u32));
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n",
    );
    let to_unicode_id = doc.add_object(Stream::new(Dictionary::new(), cmap.into_bytes()));

    // 6. Root Type0 font
    Ok(doc.add_object(Dictionary::from_iter(vec![
        ("Type", Object::Name(b"Font".to_vec())),
        ("Subtype", Object::Name(b"Type0".to_vec())),
        ("BaseFont", base_name),
        ("Encoding", Object::Name(b"Identity-H".to_vec())),
        (
            "DescendantFonts",
            Object::Array(vec![Object::Reference(cid_font_id)]),
        ),
        ("ToUnicode", Object::Reference(to_unicode_id)),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gids_of(font: &TrueTypeInfo, text: &str) -> BTreeSet<u16> {
        text.chars().map(|c| font.char_to_gid(c)).collect()
    }

    #[test]
    fn subset_keeps_glyph_ids_and_valid_checksums() {
        let Some(font) = system_font() else { return };
        let gids = gids_of(font, "GİZLİ ğüşıöç");
        assert!(!gids.contains(&0), "system font must cover Turkish");
        let subset = subset_truetype(&font.font_bytes, &gids).unwrap();
        assert!(
            subset.len() * 10 < font.font_bytes.len(),
            "subset is {} of {} bytes",
            subset.len(),
            font.font_bytes.len()
        );

        // A valid font file sums up to the magic constant as a whole …
        assert_eq!(checksum(&subset), 0xB1B0_AFBA);
        // … and every table matches its directory entry (head excludes its own field).
        for i in 0..read_u16(&subset, 4).unwrap() as usize {
            let entry = &subset[12 + i * 16..28 + i * 16];
            let tag: [u8; 4] = entry[..4].try_into().unwrap();
            let mut table = find_table(&subset, &tag).unwrap().to_vec();
            if &tag == b"head" {
                table[8..12].fill(0);
            }
            assert_eq!(read_u32(entry, 4), Some(checksum(&table)), "{:?}", tag);
        }

        let outline = |file: &[u8], gid: u16| -> Vec<u8> {
            let long = read_i16(find_table(file, b"head").unwrap(), 50).unwrap() != 0;
            let loca = find_table(file, b"loca").unwrap();
            let at = |i: usize| {
                if long {
                    read_u32(loca, i * 4).unwrap() as usize
                } else {
                    read_u16(loca, i * 2).unwrap() as usize * 2
                }
            };
            find_table(file, b"glyf").unwrap()[at(gid as usize)..at(gid as usize + 1)].to_vec()
        };
        for gid in &gids {
            let original = outline(&font.font_bytes, *gid);
            assert!(
                outline(&subset, *gid).starts_with(&original),
                "glyph {gid} changed"
            );
            for part in composite_components(&original) {
                assert!(
                    !outline(&subset, part).is_empty(),
                    "composite part {part} missing"
                );
            }
        }
        let unused = font.char_to_gid('Q');
        assert!(
            outline(&subset, unused).is_empty(),
            "unused glyph must be empty"
        );
    }

    #[test]
    fn kerned_text_width_matches_the_browser() {
        let Some(font) = system_font() else { return };
        if font.name != "ArialMT" {
            return;
        }
        // Reference values: canvas measureText() in Edge, "100px sans-serif".
        for (text, expected) in [
            ("GİZLİ BELGE", 611.33),
            ("Merhaba Dünya", 711.52),
            ("AVATAR To Ta We Yo", 954.10),
        ] {
            assert!(
                (font.text_width(text, 100.0) - expected).abs() < 0.2,
                "{text}"
            );
        }
        assert!((font.baseline_offset(100.0) - 77.58).abs() < 0.05);
    }
}
