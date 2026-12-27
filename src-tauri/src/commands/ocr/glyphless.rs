//! The font behind the invisible text layer.
//!
//! The layer is never painted, so the font needs no shapes, only a way for
//! viewers to turn character codes back into Unicode. Codes *are* UTF-16 units
//! here: Identity-H encoding, every code drawn with the same empty glyph, and a
//! ToUnicode map that says "code N is U+N". One such font serves every page and
//! every script, and costs about two kilobytes per document.

use lopdf::{dictionary, Document, Object, ObjectId, Stream, StringFormat};

pub const BASE_FONT: &[u8] = b"PDFKitGlyphless";

/// Advance width of every glyph and vertical metrics, in 1/1000 em.
pub const ADVANCE: i64 = 500;
const ASCENT: i16 = 800;
const DESCENT: i16 = -200;

/// Returns the document's glyphless font, adding it on first use.
pub fn ensure(doc: &mut Document) -> ObjectId {
    let existing = doc.objects.iter().find_map(|(id, object)| {
        let dict = object.as_dict().ok()?;
        let name = |key: &[u8]| dict.get(key).and_then(Object::as_name).ok();
        (name(b"BaseFont") == Some(BASE_FONT) && name(b"Subtype") == Some(b"Type0")).then_some(*id)
    });
    if let Some(id) = existing {
        return id;
    }

    let truetype = truetype_file();
    let length = truetype.len() as i64;
    let file = add_deflated(doc, dictionary! { "Length1" => length }, truetype);
    // Every code uses glyph 1, the empty one that has a width.
    let gid_map = add_deflated(doc, dictionary! {}, [0_u8, 1].repeat(0x1_0000));
    let to_unicode = add_deflated(doc, dictionary! {}, to_unicode_cmap().into_bytes());

    let descriptor = doc.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => Object::Name(BASE_FONT.to_vec()),
        "Flags" => 5, // fixed pitch, symbolic
        "FontBBox" => vec![0.into(), i64::from(DESCENT).into(), ADVANCE.into(), i64::from(ASCENT).into()],
        "ItalicAngle" => 0,
        "Ascent" => i64::from(ASCENT),
        "Descent" => i64::from(DESCENT),
        "CapHeight" => i64::from(ASCENT),
        "StemV" => 80,
        "FontFile2" => file,
    });
    let cid_font = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "CIDFontType2",
        "BaseFont" => Object::Name(BASE_FONT.to_vec()),
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::String(b"Adobe".to_vec(), StringFormat::Literal),
            "Ordering" => Object::String(b"Identity".to_vec(), StringFormat::Literal),
            "Supplement" => 0,
        },
        "FontDescriptor" => descriptor,
        "DW" => ADVANCE,
        "CIDToGIDMap" => gid_map,
    });
    doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => Object::Name(BASE_FONT.to_vec()),
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![cid_font.into()],
        "ToUnicode" => to_unicode,
    })
}

pub fn add_deflated(doc: &mut Document, dict: lopdf::Dictionary, data: Vec<u8>) -> ObjectId {
    let mut stream = Stream::new(dict, data);
    // Leaves the stream as it is if deflating does not pay off.
    let _ = stream.compress();
    doc.add_object(stream)
}

fn to_unicode_cmap() -> String {
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <0000> <FFFF>\n\
         endcodespacerange\n",
    );
    // A range may only vary in its last byte, and a block holds at most 100.
    let high_bytes: Vec<u32> = (0..=0xFF).collect();
    for block in high_bytes.chunks(100) {
        cmap.push_str(&format!("{} beginbfrange\n", block.len()));
        for hi in block {
            cmap.push_str(&format!("<{hi:02X}00> <{hi:02X}FF> <{hi:02X}00>\n"));
        }
        cmap.push_str("endbfrange\n");
    }
    cmap.push_str(
        "endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n",
    );
    cmap
}

/// Assembles a minimal valid TrueType file: `.notdef` plus one blank glyph.
fn truetype_file() -> Vec<u8> {
    fn be(words: &[i32]) -> Vec<u8> {
        words.iter().flat_map(|w| (*w as u16).to_be_bytes()).collect()
    }
    let (ascent, descent) = (i32::from(ASCENT), i32::from(DESCENT));
    let advance = ADVANCE as i32;

    let head = be(&[
        1, 0, // version
        1, 0, // font revision
        0, 0, // checksum adjustment, filled in below
        0x5F0F, 0x3CF5, // magic
        3, 1000, // flags, units per em
        0, 0, 0, 0, 0, 0, 0, 0, // created, modified
        0, 0, 0, 0, // glyph bounds
        0, 8, 2, 0, 0, // style, smallest ppem, direction, short loca, glyf format
    ]);
    let hhea = be(&[1, 0, ascent, descent, 0, advance, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2]);
    let hmtx = be(&[advance, 0, advance, 0]);
    let maxp = be(&[1, 0, 2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    let loca = be(&[0, 0, 0]);
    let glyf = vec![0_u8; 4]; // some sanitisers reject an empty table
    let post = be(&[3, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    // Windows Unicode subtable, format 4: only the space maps to the blank glyph.
    let cmap = be(&[
        0, 1, 3, 1, 0, 12, //
        4, 32, 0, 4, 4, 1, 0, 0x20, 0xFFFF, 0, 0x20, 0xFFFF, 1 - 0x20, 1, 0, 0,
    ]);
    let mut os2 = be(&[
        3, advance, 400, 5, 0, 650, 600, 0, 75, 650, 600, 0, 350, 50, 300, 0, // metrics
        0, 0, 0, 0, 0, // panose
        0, 1, 0, 0, 0, 0, 0, 0, // unicode ranges: basic latin
    ]);
    os2.extend_from_slice(b"PKIT");
    os2.extend(be(&[
        0x40, 0x20, 0x20, ascent, descent, 0, ascent, -descent, // selection, char range, heights
        0, 1, 0, 0, 500, 700, 0, 0x20, 1, // code pages, x/cap height, default/break char
    ]));
    let name = {
        let text: Vec<u8> = String::from_utf8_lossy(BASE_FONT)
            .encode_utf16()
            .flat_map(u16::to_be_bytes)
            .collect();
        let ids = [1, 4, 6];
        let mut table = be(&[0, ids.len() as i32, 6 + 12 * ids.len() as i32]);
        for id in ids {
            table.extend(be(&[3, 1, 0x409, id, text.len() as i32, 0]));
        }
        table.extend(text);
        table
    };

    let tables: [(&[u8; 4], Vec<u8>); 10] = [
        (b"OS/2", os2),
        (b"cmap", cmap),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
        (b"name", name),
        (b"post", post),
    ];

    let checksum = |data: &[u8]| {
        data.chunks(4).fold(0_u32, |sum, chunk| {
            let mut word = [0_u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum.wrapping_add(u32::from_be_bytes(word))
        })
    };

    let mut file = be(&[1, 0, tables.len() as i32, 128, 3, tables.len() as i32 * 16 - 128]);
    let mut offset = 12 + 16 * tables.len();
    let mut head_offset = 0;
    for (tag, data) in &tables {
        if *tag == b"head" {
            head_offset = offset;
        }
        file.extend_from_slice(*tag);
        for value in [checksum(data), offset as u32, data.len() as u32] {
            file.extend(value.to_be_bytes());
        }
        offset += data.len().next_multiple_of(4);
    }
    for (_, data) in &tables {
        file.extend_from_slice(data);
        file.resize(file.len().next_multiple_of(4), 0);
    }
    let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(checksum(&file));
    file[head_offset + 8..head_offset + 12].copy_from_slice(&adjustment.to_be_bytes());
    file
}
