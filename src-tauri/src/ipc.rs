//! Binary transport over the Tauri IPC.
//!
//! Returning `Vec<u8>` from a command (or taking one as an argument) makes
//! Tauri send the bytes as a JSON array of numbers: about 3.6 characters per
//! byte, plus parsing on both sides. Large payloads use raw bodies instead.
//!
//! * One blob, no metadata: return [`tauri::ipc::Response::new(bytes)`].
//! * Metadata and/or several blobs, in either direction: use a *frame*.
//!
//! ```text
//! [u32 LE json length][UTF-8 json] ( [u32 LE blob length][blob bytes] )*
//! ```
//!
//! The JavaScript counterpart is `src/lib/ipc.ts`; keep both in sync.
//!
//! If the webview cannot use Tauri's custom protocol, Tauri falls back to
//! `postMessage`, where a raw body arrives as a JSON array of numbers. Both
//! forms are accepted here, and `ipc.ts` accepts both forms of a response.

use crate::error::PdfError;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::ops::Range;
use tauri::ipc::{InvokeBody, Request, Response};

const LEN_SIZE: usize = 4;

fn malformed(detail: &str) -> PdfError {
    PdfError::Custom(format!("Geçersiz ikili veri paketi: {detail}"))
}

/// Copies the raw body out of a request, so it can move to a blocking thread.
pub fn request_bytes(request: &Request<'_>) -> Result<Vec<u8>, PdfError> {
    body_bytes(request.body())
}

fn body_bytes(body: &InvokeBody) -> Result<Vec<u8>, PdfError> {
    match body {
        InvokeBody::Raw(bytes) => Ok(bytes.clone()),
        // postMessage fallback
        InvokeBody::Json(serde_json::Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| malformed("bayt dizisi bekleniyordu"))
            })
            .collect(),
        InvokeBody::Json(_) => Err(malformed("ikili gövde bekleniyordu")),
    }
}

/// A parsed frame. Owns the body, so blobs are borrowed without extra copies.
#[derive(Debug)]
pub struct Frame {
    body: Vec<u8>,
    json: Range<usize>,
    blobs: Vec<Range<usize>>,
}

impl Frame {
    pub fn from_request(request: &Request<'_>) -> Result<Self, PdfError> {
        Self::parse(request_bytes(request)?)
    }

    /// Validates every length against the bytes that are really there.
    /// Truncated input and trailing garbage are both rejected.
    pub fn parse(body: Vec<u8>) -> Result<Self, PdfError> {
        let mut pos = 0usize;
        let json = next_section(&body, &mut pos)?;
        let mut blobs = Vec::new();
        while pos < body.len() {
            blobs.push(next_section(&body, &mut pos)?);
        }
        Ok(Self { body, json, blobs })
    }

    pub fn meta<T: DeserializeOwned>(&self) -> Result<T, PdfError> {
        serde_json::from_slice(&self.body[self.json.clone()])
            .map_err(|e| malformed(&e.to_string()))
    }

    pub fn blob_count(&self) -> usize {
        self.blobs.len()
    }

    pub fn blob(&self, index: usize) -> Result<&[u8], PdfError> {
        self.blobs
            .get(index)
            .map(|range| &self.body[range.clone()])
            .ok_or_else(|| malformed(&format!("{index}. veri bölümü eksik")))
    }

    /// Splits the blobs into `count` required ones and an optional last one.
    pub fn blobs_and_optional(&self, count: usize) -> Result<(Vec<&[u8]>, Option<&[u8]>), PdfError> {
        if self.blob_count() > count + 1 {
            return Err(malformed("fazladan veri bölümü"));
        }
        let required = (0..count).map(|i| self.blob(i)).collect::<Result<_, _>>()?;
        Ok((required, self.blob(count).ok()))
    }
}

fn next_section(body: &[u8], pos: &mut usize) -> Result<Range<usize>, PdfError> {
    let start = pos
        .checked_add(LEN_SIZE)
        .filter(|&start| start <= body.len())
        .ok_or_else(|| malformed("uzunluk alanı eksik"))?;
    let mut len = [0u8; LEN_SIZE];
    len.copy_from_slice(&body[*pos..start]);
    let end = usize::try_from(u32::from_le_bytes(len))
        .ok()
        .and_then(|len| start.checked_add(len))
        .filter(|&end| end <= body.len())
        .ok_or_else(|| malformed("bölüm uzunluğu veriyi aşıyor"))?;
    *pos = end;
    Ok(start..end)
}

fn section_len(len: usize) -> Result<[u8; LEN_SIZE], PdfError> {
    u32::try_from(len)
        .map(u32::to_le_bytes)
        .map_err(|_| PdfError::Custom("Veri aktarım için çok büyük (4 GB sınırı).".into()))
}

/// Builds a frame from metadata and blobs.
pub fn build_frame<T: Serialize>(meta: &T, blobs: &[&[u8]]) -> Result<Vec<u8>, PdfError> {
    let json = serde_json::to_vec(meta).map_err(|e| PdfError::Custom(e.to_string()))?;
    let total = LEN_SIZE + json.len() + blobs.iter().map(|b| LEN_SIZE + b.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&section_len(json.len())?);
    out.extend_from_slice(&json);
    for blob in blobs {
        out.extend_from_slice(&section_len(blob.len())?);
        out.extend_from_slice(blob);
    }
    Ok(out)
}

/// Builds a framed command response.
pub fn frame_response<T: Serialize>(meta: &T, blobs: &[&[u8]]) -> Result<Response, PdfError> {
    build_frame(meta, blobs).map(Response::new)
}

/// A frame whose first blob is read straight into its final position, so a
/// large file needs no second copy. The metadata usually depends on that blob,
/// so room for it is reserved up front and padded with JSON whitespace.
pub struct ReservedFrame {
    buf: Vec<u8>,
}

impl ReservedFrame {
    const RESERVED_JSON: usize = 1024;
    const HEADER: usize = LEN_SIZE + Self::RESERVED_JSON + LEN_SIZE;

    /// Reads all of `source`; `size_hint` only sizes the allocation.
    pub fn read(source: &mut impl std::io::Read, size_hint: usize) -> Result<Self, PdfError> {
        let mut buf = Vec::with_capacity(Self::HEADER.saturating_add(size_hint).saturating_add(1));
        buf.resize(Self::HEADER, b' ');
        source.read_to_end(&mut buf)?;
        Ok(Self { buf })
    }

    pub fn blob(&self) -> &[u8] {
        &self.buf[Self::HEADER..]
    }

    /// Writes the metadata and appends any further blobs.
    pub fn finish<T: Serialize>(mut self, meta: &T, more: &[&[u8]]) -> Result<Vec<u8>, PdfError> {
        let json = serde_json::to_vec(meta).map_err(|e| PdfError::Custom(e.to_string()))?;
        if json.len() > Self::RESERVED_JSON {
            let mut blobs = vec![self.blob()];
            blobs.extend_from_slice(more);
            return build_frame(meta, &blobs);
        }
        let blob_len = section_len(self.blob().len())?;
        let json_end = LEN_SIZE + Self::RESERVED_JSON;
        self.buf[..LEN_SIZE].copy_from_slice(&section_len(Self::RESERVED_JSON)?);
        self.buf[LEN_SIZE..LEN_SIZE + json.len()].copy_from_slice(&json);
        self.buf[json_end..Self::HEADER].copy_from_slice(&blob_len);
        for blob in more {
            self.buf.extend_from_slice(&section_len(blob.len())?);
            self.buf.extend_from_slice(blob);
        }
        Ok(self.buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn roundtrip_with_metadata_and_blobs() {
        let meta = json!({ "path": "C:/Belgeler/şğüİ.pdf", "n": 3 });
        let big = vec![7u8; 70_000];
        let body = build_frame(&meta, &[b"", b"\x00\xff", &big]).unwrap();
        let frame = Frame::parse(body).unwrap();
        assert_eq!(frame.meta::<Value>().unwrap(), meta);
        assert_eq!(frame.blob_count(), 3);
        assert_eq!(frame.blob(0).unwrap(), b"");
        assert_eq!(frame.blob(1).unwrap(), b"\x00\xff");
        assert_eq!(frame.blob(2).unwrap(), &big[..]);
        assert!(frame.blob(3).is_err());
    }

    #[test]
    fn matches_the_documented_layout() {
        let body = build_frame(&json!({}), &[b"ab"]).unwrap();
        assert_eq!(body, b"\x02\0\0\0{}\x02\0\0\0ab");
    }

    #[test]
    fn rejects_every_truncation() {
        let body = build_frame(&json!({ "a": 1 }), &[b"hello", b"world"]).unwrap();
        // Cutting exactly after a section leaves a valid, shorter frame; every
        // other cut must fail.
        let boundaries = [body.len() - 9, body.len() - 18];
        for cut in 0..body.len() {
            let parsed = Frame::parse(body[..cut].to_vec());
            assert_eq!(parsed.is_ok(), boundaries.contains(&cut), "cut at {cut}");
        }
    }

    #[test]
    fn rejects_malformed_lengths_and_trailing_bytes() {
        assert!(Frame::parse(vec![]).is_err());
        assert!(Frame::parse(vec![0xff; 4]).is_err());
        assert!(Frame::parse(vec![0xff; 64]).is_err());
        let mut body = build_frame(&json!({}), &[b"x"]).unwrap();
        body.extend_from_slice(&[0, 0]);
        assert!(Frame::parse(body).is_err());
        let mut body = build_frame(&json!({}), &[b"x"]).unwrap();
        let at = body.len() - 5;
        body[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Frame::parse(body).is_err());
    }

    #[test]
    fn rejects_bad_metadata() {
        for json in [&b"{"[..], b"\xff\xfe", b""] {
            let mut body = (json.len() as u32).to_le_bytes().to_vec();
            body.extend_from_slice(json);
            assert!(Frame::parse(body).unwrap().meta::<Value>().is_err());
        }
        #[derive(Debug, serde::Deserialize)]
        struct Meta {
            #[allow(dead_code)]
            path: String,
        }
        let frame = Frame::parse(build_frame(&json!({ "path": 5 }), &[]).unwrap()).unwrap();
        assert!(frame.meta::<Meta>().is_err());
    }

    #[test]
    fn optional_last_blob() {
        let frame = Frame::parse(build_frame(&json!({}), &[b"a", b"b"]).unwrap()).unwrap();
        assert_eq!(frame.blobs_and_optional(1).unwrap(), (vec![&b"a"[..]], Some(&b"b"[..])));
        assert_eq!(frame.blobs_and_optional(2).unwrap(), (vec![&b"a"[..], &b"b"[..]], None));
        assert!(frame.blobs_and_optional(0).is_err());
        assert!(frame.blobs_and_optional(3).is_err());
    }

    #[test]
    fn accepts_the_post_message_fallback() {
        let raw = build_frame(&json!({ "a": 1 }), &[b"\x00\x80\xff"]).unwrap();
        let as_json = InvokeBody::Json(json!(raw));
        assert_eq!(body_bytes(&as_json).unwrap(), raw);
        assert_eq!(body_bytes(&InvokeBody::Raw(raw.clone())).unwrap(), raw);

        for bad in [json!([1, 256]), json!([-1]), json!([1.5]), json!(["a"]), json!({}), json!(null)] {
            assert!(body_bytes(&InvokeBody::Json(bad)).is_err());
        }
    }

    #[test]
    fn reserved_frame_equals_a_normal_frame() {
        let data = vec![9u8; 5000];
        let reserved = ReservedFrame::read(&mut &data[..], 10).unwrap();
        assert_eq!(reserved.blob(), &data[..]);
        let frame = Frame::parse(reserved.finish(&json!({ "v": "1.7" }), &[b"notes"]).unwrap()).unwrap();
        assert_eq!(frame.meta::<Value>().unwrap(), json!({ "v": "1.7" }));
        assert_eq!(frame.blob(0).unwrap(), &data[..]);
        assert_eq!(frame.blob(1).unwrap(), b"notes");

        // Metadata larger than the reserved room still produces a valid frame.
        let long = "x".repeat(5000);
        let reserved = ReservedFrame::read(&mut &data[..], data.len()).unwrap();
        let frame = Frame::parse(reserved.finish(&json!({ "v": long }), &[]).unwrap()).unwrap();
        assert_eq!(frame.meta::<Value>().unwrap()["v"], long);
        assert_eq!(frame.blob(0).unwrap(), &data[..]);
    }
}
