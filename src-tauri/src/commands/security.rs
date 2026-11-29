use crate::commands::forms::decode_pdf_string;
use crate::error::PdfError;
use crate::types::OpResult;
use lopdf::encryption::crypt_filters::{Aes128CryptFilter, Aes256CryptFilter, CryptFilter};
use lopdf::encryption::{EncryptionState, EncryptionVersion, Permissions};
use lopdf::{Document, Object, ObjectId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EncryptionPermissions {
    #[serde(default = "default_true")]
    pub allow_print: bool,
    #[serde(default = "default_true")]
    pub allow_copy: bool,
    #[serde(default = "default_true")]
    pub allow_modify: bool,
    #[serde(default = "default_true")]
    pub allow_annotate: bool,
}

impl Default for EncryptionPermissions {
    fn default() -> Self {
        Self {
            allow_print: true,
            allow_copy: true,
            allow_modify: true,
            allow_annotate: true,
        }
    }
}

/// Encrypts a PDF with AES-256 (default, V5 / PDF 2.0 / ISO 32000-2) or AES-128 (V4).
///
/// - `user_password`: required to open the document (may be empty to only
///   restrict permissions).
/// - `owner_password`: required to change permissions; falls back to the
///   user password when empty.
/// - `permissions`: granular permission flags (printing, copying, modification, annotations).
/// - `algorithm`: "aes256" (default) or "aes128".
#[tauri::command]
pub async fn encrypt_pdf(
    input: String,
    output: String,
    user_password: String,
    owner_password: String,
    permissions: Option<EncryptionPermissions>,
    algorithm: Option<String>,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        encrypt_document(
            Path::new(&input),
            Path::new(&output),
            &user_password,
            &owner_password,
            permissions.unwrap_or_default(),
            algorithm.as_deref().unwrap_or("aes256"),
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// Removes password protection. Requires the current user or owner password.
#[tauri::command]
pub async fn decrypt_pdf(
    input: String,
    output: String,
    password: String,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        decrypt_document(Path::new(&input), Path::new(&output), &password)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

/// 16 cryptographically secure random bytes for PDF File ID using OS entropy.
fn random_file_id() -> Vec<u8> {
    let mut buf = [0u8; 16];
    if getrandom::getrandom(&mut buf).is_err() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut x = nanos ^ ((std::process::id() as u128) << 64);
        for b in buf.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xFF) as u8;
        }
    }
    buf.to_vec()
}

fn encrypt_document(
    input: &Path,
    output: &Path,
    user_password: &str,
    owner_password: &str,
    permissions: EncryptionPermissions,
    algorithm: &str,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = Document::load(input)?;
    if doc.is_encrypted() {
        return Err(PdfError::Encrypted);
    }

    // Encryption requires a file /ID in the trailer; generate one if absent.
    if doc.trailer.get(b"ID").is_err() {
        let id = Object::Array(vec![
            Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
            Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
        ]);
        doc.trailer.set("ID", id);
    }

    let owner = if owner_password.is_empty() {
        user_password
    } else {
        owner_password
    };

    // Build permissions bitflags
    let mut perms = Permissions::empty();
    perms.insert(Permissions::COPYABLE_FOR_ACCESSIBILITY);
    if permissions.allow_print {
        perms.insert(Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY);
    }
    if permissions.allow_copy {
        perms.insert(Permissions::COPYABLE);
    }
    if permissions.allow_modify {
        perms.insert(Permissions::MODIFIABLE | Permissions::ASSEMBLABLE);
    }
    if permissions.allow_annotate {
        perms.insert(Permissions::ANNOTABLE | Permissions::FILLABLE);
    }

    let state = if algorithm.eq_ignore_ascii_case("aes128") {
        let mut crypt_filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
        crypt_filters.insert(b"StdCF".to_vec(), Arc::new(Aes128CryptFilter));
        EncryptionState::try_from(EncryptionVersion::V4 {
            document: &doc,
            encrypt_metadata: true,
            crypt_filters,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password,
            permissions: perms,
        })?
    } else {
        // AES-256 (Revision 5/6 standard handler)
        let mut crypt_filters: BTreeMap<Vec<u8>, Arc<dyn CryptFilter>> = BTreeMap::new();
        crypt_filters.insert(b"StdCF".to_vec(), Arc::new(Aes256CryptFilter));
        let mut key = [0u8; 32];
        if getrandom::getrandom(&mut key).is_err() {
            let rand_bytes = random_file_id();
            key[..16].copy_from_slice(&rand_bytes);
            key[16..].copy_from_slice(&random_file_id());
        }
        EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters,
            file_encryption_key: &key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: owner,
            user_password,
            permissions: perms,
        })?
    };


    let page_count = doc.get_pages().len() as u32;
    doc.encrypt(&state)?;
    doc.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    drop(doc);
    Ok(result)
}

fn decrypt_document(input: &Path, output: &Path, password: &str) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    // `Document::load` refuses to materialize objects of encrypted files;
    // `load_with_password` authenticates and decrypts everything eagerly.
    // A wrong password fails right here.
    let mut doc = Document::load_with_password(input, password)
        .map_err(|_| PdfError::WrongPassword)?;

    // Fully detach encryption: drop the trailer entry AND the in-memory
    // state so the saved file is written plain.
    doc.trailer.remove(b"Encrypt");
    doc.encryption_state = None;

    let page_count = doc.get_pages().len() as u32;
    doc.compress();
    doc.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    drop(doc);
    Ok(result)
}

/// Decrypts a password-protected PDF in-memory and returns unlocked PDF bytes
/// for immediate display and editing without writing a decrypted copy to disk.
#[tauri::command]
pub async fn decrypt_pdf_to_bytes(input: String, password: String) -> Result<Vec<u8>, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut doc = Document::load_with_password(Path::new(&input), &password)
            .map_err(|_| PdfError::WrongPassword)?;
        doc.trailer.remove(b"Encrypt");
        doc.encryption_state = None;
        let mut buf = Vec::new();
        doc.save_to(&mut buf)?;
        Ok(buf)
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn load_doc_optional_password(path: &Path, password: Option<&str>) -> Result<Document, PdfError> {
    if let Some(pw) = password.filter(|p| !p.is_empty()) {
        let mut doc = Document::load_with_password(path, pw)
            .map_err(|_| PdfError::WrongPassword)?;
        doc.trailer.remove(b"Encrypt");
        doc.encryption_state = None;
        Ok(doc)
    } else {
        let doc = Document::load(path)?;
        if doc.is_encrypted() {
            let mut unlocked = Document::load_with_password(path, "")
                .map_err(|_| PdfError::Encrypted)?;
            unlocked.trailer.remove(b"Encrypt");
            unlocked.encryption_state = None;
            Ok(unlocked)
        } else {
            Ok(doc)
        }
    }
}

// ============================================================================
// Digital Signature / PAdES Inspection (E-İmza / Mali Mühür)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct SignatureInfo {
    pub field_name: String,
    pub signer_name: String,
    pub issuer_name: String,
    pub serial_number: Option<String>,
    pub signing_time: Option<String>,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub sub_filter: String,
    pub is_pades: bool,
    pub byte_range_valid: bool,
    pub covers_whole_document: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SignatureVerificationResult {
    pub has_signatures: bool,
    pub signatures: Vec<SignatureInfo>,
}

#[tauri::command]
pub async fn verify_pdf_signatures(
    input: String,
    password: Option<String>,
) -> Result<SignatureVerificationResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        inspect_signatures_sync(Path::new(&input), password.as_deref())
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn format_pdf_date(raw: &str) -> String {
    let clean = raw.trim().strip_prefix("D:").unwrap_or(raw.trim());
    let digits: String = clean.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 12 {
        let y = &digits[0..4];
        let m = &digits[4..6];
        let d = &digits[6..8];
        let hh = &digits[8..10];
        let mm = &digits[10..12];
        format!("{}.{}.{} {}:{}", d, m, y, hh, mm)
    } else if digits.len() >= 8 {
        let y = &digits[0..4];
        let m = &digits[4..6];
        let d = &digits[6..8];
        format!("{}.{}.{}", d, m, y)
    } else {
        raw.to_string()
    }
}

fn deref_dict<'a>(doc: &'a Document, obj: &'a Object) -> Option<&'a lopdf::Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Reference(id) => doc.get_object(*id).ok().and_then(|o| o.as_dict().ok()),
        _ => None,
    }
}

fn obj_to_string(doc: &Document, obj: &Object) -> Option<String> {
    let resolved = match obj {
        Object::Reference(id) => doc.get_object(*id).ok()?,
        other => other,
    };
    match resolved {
        Object::String(bytes, _) => Some(decode_pdf_string(bytes)),
        Object::Name(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

// Minimal safe ASN.1 DER TLV parser for extracting X.509 certificate metadata from PKCS#7 / CMS
struct DerTlv<'a> {
    tag: u8,
    content: &'a [u8],
    rest: &'a [u8],
}

fn read_der_tlv(data: &[u8]) -> Option<DerTlv<'_>> {
    let &tag = data.first()?;
    if tag == 0x00 && data.get(1) == Some(&0x00) {
        return None;
    }
    let &len_byte = data.get(1)?;
    let (header_len, content_len): (usize, usize) = if len_byte < 0x80 {
        (2, len_byte as usize)
    } else {
        let num_octets = (len_byte & 0x7F) as usize;
        if num_octets == 0 || num_octets > 4 || data.len() < 2 + num_octets {
            return None;
        }
        let mut len: usize = 0;
        for &b in &data[2..2 + num_octets] {
            len = len.checked_shl(8)?.checked_add(b as usize)?;
        }
        (2 + num_octets, len)
    };
    let end = header_len.checked_add(content_len)?;
    if end > data.len() {
        return None;
    }
    Some(DerTlv {
        tag,
        content: &data[header_len..end],
        rest: &data[end..],
    })
}

fn decode_der_string(tag: u8, bytes: &[u8]) -> Option<String> {
    match tag {
        0x0C | 0x13 | 0x16 => Some(String::from_utf8_lossy(bytes).trim().to_string()),
        0x14 => Some(bytes.iter().map(|&b| b as char).collect::<String>().trim().to_string()),
        0x1E => {
            let u16s: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|c| ((c[0] as u16) << 8) | (c[1] as u16))
                .collect();
            Some(String::from_utf16_lossy(&u16s).trim().to_string())
        }
        _ => None,
    }
}

#[derive(Default, Clone)]
struct ParsedName {
    cn: Option<String>,
    org: Option<String>,
    serial: Option<String>,
    raw_bytes: Vec<u8>,
}

impl ParsedName {
    fn display(&self) -> Option<String> {
        match (&self.cn, &self.org) {
            (Some(cn), Some(org)) if cn != org => Some(format!("{} ({})", cn, org)),
            (Some(cn), _) => Some(cn.clone()),
            (None, Some(org)) => Some(org.clone()),
            (None, None) => None,
        }
    }
}

fn parse_x509_name(seq_content: &[u8]) -> ParsedName {
    let mut name = ParsedName::default();
    let mut cursor = seq_content;
    while let Some(set_tlv) = read_der_tlv(cursor) {
        cursor = set_tlv.rest;
        if set_tlv.tag != 0x31 {
            continue;
        }
        let mut set_cur = set_tlv.content;
        while let Some(attr_seq) = read_der_tlv(set_cur) {
            set_cur = attr_seq.rest;
            if attr_seq.tag != 0x30 {
                continue;
            }
            if let Some(oid_tlv) = read_der_tlv(attr_seq.content) {
                if oid_tlv.tag == 0x06 {
                    if let Some(val_tlv) = read_der_tlv(oid_tlv.rest) {
                        if let Some(val) = decode_der_string(val_tlv.tag, val_tlv.content) {
                            if !val.is_empty() {
                                match oid_tlv.content {
                                    [0x55, 0x04, 0x03] => {
                                        if name.cn.is_none() {
                                            name.cn = Some(val);
                                        }
                                    }
                                    [0x55, 0x04, 0x0A] => {
                                        if name.org.is_none() {
                                            name.org = Some(val);
                                        }
                                    }
                                    [0x55, 0x04, 0x05] => {
                                        if name.serial.is_none() {
                                            name.serial = Some(val);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    name
}

#[derive(Clone)]
struct ParsedCert {
    serial_hex: String,
    issuer: ParsedName,
    subject: ParsedName,
}

fn parse_x509_cert(cert_der: &[u8]) -> Option<ParsedCert> {
    let outer = read_der_tlv(cert_der)?;
    if outer.tag != 0x30 {
        return None;
    }
    let tbs = read_der_tlv(outer.content)?;
    if tbs.tag != 0x30 {
        return None;
    }
    let mut cur = tbs.content;
    // Optional [0] EXPLICIT version
    let mut next = read_der_tlv(cur)?;
    if next.tag == 0xA0 {
        cur = next.rest;
        next = read_der_tlv(cur)?;
    }
    // serialNumber INTEGER (0x02)
    if next.tag != 0x02 {
        return None;
    }
    let serial_hex = next
        .content
        .iter()
        .map(|b| format!("{:02X}", b))
        .collect::<Vec<_>>()
        .join(":");
    // signature AlgorithmIdentifier (0x30)
    let sig_alg = read_der_tlv(next.rest)?;
    if sig_alg.tag != 0x30 {
        return None;
    }
    // issuer Name (0x30)
    let issuer_tlv = read_der_tlv(sig_alg.rest)?;
    if issuer_tlv.tag != 0x30 {
        return None;
    }
    let mut issuer = parse_x509_name(issuer_tlv.content);
    issuer.raw_bytes = issuer_tlv.content.to_vec();
    // validity Validity (0x30)
    let validity_tlv = read_der_tlv(issuer_tlv.rest)?;
    if validity_tlv.tag != 0x30 {
        return None;
    }
    // subject Name (0x30)
    let subject_tlv = read_der_tlv(validity_tlv.rest)?;
    if subject_tlv.tag != 0x30 {
        return None;
    }
    let mut subject = parse_x509_name(subject_tlv.content);
    subject.raw_bytes = subject_tlv.content.to_vec();

    Some(ParsedCert {
        serial_hex,
        issuer,
        subject,
    })
}

struct Pkcs7CertSummary {
    signer_name: Option<String>,
    issuer_name: Option<String>,
    serial_number: Option<String>,
}

fn parse_pkcs7_certs(der: &[u8]) -> Pkcs7CertSummary {
    let mut certs: Vec<ParsedCert> = Vec::new();
    let mut signer_issuers_and_serials: Vec<(Vec<u8>, String)> = Vec::new();

    if let Some(content_info) = read_der_tlv(der) {
        if content_info.tag == 0x30 {
            if let Some(oid) = read_der_tlv(content_info.content) {
                if let Some(wrapped) = read_der_tlv(oid.rest) {
                    if wrapped.tag == 0xA0 {
                        if let Some(signed_data) = read_der_tlv(wrapped.content) {
                            if signed_data.tag == 0x30 {
                                let mut cur = signed_data.content;
                                // Walk children of SignedData
                                while let Some(child) = read_der_tlv(cur) {
                                    cur = child.rest;
                                    // [0] IMPLICIT certificates (0xA0)
                                    if child.tag == 0xA0 {
                                        let mut c_cur = child.content;
                                        while !c_cur.is_empty() {
                                            if let Some(cert_tlv) = read_der_tlv(c_cur) {
                                                let total_cert_len = c_cur.len() - cert_tlv.rest.len();
                                                if let Some(parsed) = parse_x509_cert(&c_cur[..total_cert_len]) {
                                                    certs.push(parsed);
                                                }
                                                c_cur = cert_tlv.rest;
                                            } else {
                                                break;
                                            }
                                        }
                                    } else if child.tag == 0x31 && cur.is_empty() {
                                        // Final SET in SignedData is SignerInfos
                                        let mut si_cur = child.content;
                                        while let Some(si_seq) = read_der_tlv(si_cur) {
                                            si_cur = si_seq.rest;
                                            if si_seq.tag == 0x30 {
                                                if let Some(ver) = read_der_tlv(si_seq.content) {
                                                    if let Some(sid) = read_der_tlv(ver.rest) {
                                                        if sid.tag == 0x30 {
                                                            // IssuerAndSerialNumber
                                                            if let Some(iss) = read_der_tlv(sid.content) {
                                                                if let Some(ser) = read_der_tlv(iss.rest) {
                                                                    if iss.tag == 0x30 && ser.tag == 0x02 {
                                                                        let ser_hex = ser
                                                                            .content
                                                                            .iter()
                                                                            .map(|b| format!("{:02X}", b))
                                                                            .collect::<Vec<_>>()
                                                                            .join(":");
                                                                        signer_issuers_and_serials.push((iss.content.to_vec(), ser_hex));
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Pick best matching end-entity signer certificate
    let matched_cert = signer_issuers_and_serials.iter().find_map(|(iss_bytes, ser_hex)| {
        certs.iter().find(|c| &c.serial_hex == ser_hex && &c.issuer.raw_bytes == iss_bytes)
    });

    let chosen = matched_cert.or_else(|| {
        // Prefer leaf cert whose subject != issuer
        certs
            .iter()
            .find(|c| c.subject.raw_bytes != c.issuer.raw_bytes)
            .or_else(|| certs.first())
    });

    if let Some(c) = chosen {
        Pkcs7CertSummary {
            signer_name: c.subject.display(),
            issuer_name: c.issuer.display(),
            serial_number: c
                .subject
                .serial
                .clone()
                .or_else(|| Some(c.serial_hex.clone())),
        }
    } else {
        Pkcs7CertSummary {
            signer_name: None,
            issuer_name: None,
            serial_number: None,
        }
    }
}

fn inspect_signatures_sync(
    path: &Path,
    password: Option<&str>,
) -> Result<SignatureVerificationResult, PdfError> {
    let raw_bytes = std::fs::read(path)?;
    let doc = load_doc_optional_password(path, password)?;

    let mut signatures = Vec::new();
    let mut seen_sig_ids = std::collections::HashSet::<ObjectId>::new();

    // First scan widget / signature form fields cleanly via AcroForm & pages, then fallback to any /Type /Sig
    let mut candidate_sigs: Vec<(String, &lopdf::Dictionary)> = Vec::new();

    for (&obj_id, obj) in &doc.objects {
        if let Ok(dict) = obj.as_dict() {
            let is_sig_field = dict
                .get(b"FT")
                .ok()
                .and_then(|o| o.as_name().ok())
                .map_or(false, |n| n == b"Sig");

            if is_sig_field {
                let field_name = dict
                    .get(b"T")
                    .ok()
                    .and_then(|o| obj_to_string(&doc, o))
                    .unwrap_or_else(|| format!("İmza Alanı ({}:{})", obj_id.0, obj_id.1));

                if let Ok(v_obj) = dict.get(b"V") {
                    if let Object::Reference(sig_id) = v_obj {
                        if seen_sig_ids.insert(*sig_id) {
                            if let Some(sig_dict) = deref_dict(&doc, v_obj) {
                                candidate_sigs.push((field_name, sig_dict));
                            }
                        }
                    } else if let Object::Dictionary(sig_dict) = v_obj {
                        candidate_sigs.push((field_name, sig_dict));
                    }
                }
            }
        }
    }

    // Second pass: catch standalone /Type /Sig dicts not referenced by an /FT /Sig widget
    for (&obj_id, obj) in &doc.objects {
        if seen_sig_ids.contains(&obj_id) {
            continue;
        }
        if let Ok(dict) = obj.as_dict() {
            let is_sig_type = dict
                .get(b"Type")
                .ok()
                .and_then(|o| o.as_name().ok())
                .map_or(false, |n| n == b"Sig");
            let has_byterange = dict.has(b"ByteRange") && dict.has(b"Contents");
            if is_sig_type || has_byterange {
                seen_sig_ids.insert(obj_id);
                candidate_sigs.push((format!("Sayısal İmza #{}", signatures.len() + 1), dict));
            }
        }
    }

    for (field_name, sig_dict) in candidate_sigs {
        let sub_filter = sig_dict
            .get(b"SubFilter")
            .ok()
            .and_then(|o| obj_to_string(&doc, o))
            .unwrap_or_else(|| "Bilinmiyor".to_string());

        let is_pades = sub_filter.eq_ignore_ascii_case("ETSI.CAdES.detached")
            || sub_filter.eq_ignore_ascii_case("ETSI.RFC3161")
            || sub_filter.to_ascii_lowercase().contains("cades")
            || sub_filter.to_ascii_lowercase().contains("pades");

        let pdf_name = sig_dict
            .get(b"Name")
            .ok()
            .and_then(|o| obj_to_string(&doc, o))
            .filter(|s| !s.trim().is_empty());

        let signing_time = sig_dict
            .get(b"M")
            .ok()
            .and_then(|o| obj_to_string(&doc, o))
            .map(|s| format_pdf_date(&s));

        let reason = sig_dict
            .get(b"Reason")
            .ok()
            .and_then(|o| obj_to_string(&doc, o))
            .filter(|s| !s.trim().is_empty());

        let location = sig_dict
            .get(b"Location")
            .ok()
            .and_then(|o| obj_to_string(&doc, o))
            .filter(|s| !s.trim().is_empty());

        let mut byte_range_valid = false;
        let mut covers_whole_document = false;
        if let Ok(br_obj) = sig_dict.get(b"ByteRange") {
            let resolved_br = match br_obj {
                Object::Reference(id) => doc.get_object(*id).ok(),
                other => Some(other),
            };
            if let Some(Object::Array(arr)) = resolved_br {
                if arr.len() == 4 {
                    let nums: Vec<Option<i64>> = arr
                        .iter()
                        .map(|o| match o {
                            Object::Integer(i) => Some(*i),
                            _ => None,
                        })
                        .collect();
                    if let [Some(o1), Some(l1), Some(o2), Some(l2)] =
                        [nums[0], nums[1], nums[2], nums[3]]
                    {
                        if o1 == 0 && l1 > 0 && o2 > o1 + l1 && l2 > 0 {
                            let end = (o2 as u64).saturating_add(l2 as u64);
                            let file_len = raw_bytes.len() as u64;
                            if end <= file_len {
                                byte_range_valid = true;
                                covers_whole_document = end == file_len;
                            }
                        }
                    }
                }
            }
        }

        let pkcs7_summary = sig_dict
            .get(b"Contents")
            .ok()
            .and_then(|o| match o {
                Object::String(bytes, _) => Some(parse_pkcs7_certs(bytes)),
                Object::Reference(id) => doc.get_object(*id).ok().and_then(|r| {
                    if let Object::String(bytes, _) = r {
                        Some(parse_pkcs7_certs(bytes))
                    } else {
                        None
                    }
                }),
                _ => None,
            })
            .unwrap_or(Pkcs7CertSummary {
                signer_name: None,
                issuer_name: None,
                serial_number: None,
            });

        let signer_name = pkcs7_summary
            .signer_name
            .or(pdf_name)
            .unwrap_or_else(|| "Bilinmeyen İmza Sahibi".to_string());

        let issuer_name = pkcs7_summary
            .issuer_name
            .unwrap_or_else(|| "Sertifika Sağlayıcısı Okunamadı".to_string());

        signatures.push(SignatureInfo {
            field_name,
            signer_name,
            issuer_name,
            serial_number: pkcs7_summary.serial_number,
            signing_time,
            reason,
            location,
            sub_filter,
            is_pades,
            byte_range_valid,
            covers_whole_document,
        });
    }

    Ok(SignatureVerificationResult {
        has_signatures: !signatures.is_empty(),
        signatures,
    })
}

// ============================================================================
// Metadata Inspection & Document Sanitization (İz & Gizli Veri Temizleyici)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
pub struct MetadataField {
    pub key: String,
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PdfMetadataReport {
    pub info_fields: Vec<MetadataField>,
    pub has_xmp_metadata: bool,
    pub has_javascript: bool,
    pub embedded_files_count: u32,
    pub annotations_count: u32,
    pub form_fields_count: u32,
    pub has_signatures: bool,
    pub signature_count: u32,
}

#[tauri::command]
pub async fn inspect_pdf_metadata(
    input: String,
    password: Option<String>,
) -> Result<PdfMetadataReport, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        inspect_metadata_sync(Path::new(&input), password.as_deref())
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

#[tauri::command]
pub async fn sanitize_pdf(
    input: String,
    output: String,
    password: Option<String>,
    remove_annotations: bool,
    flatten_forms: bool,
) -> Result<OpResult, PdfError> {
    tauri::async_runtime::spawn_blocking(move || {
        sanitize_document_sync(
            Path::new(&input),
            Path::new(&output),
            password.as_deref(),
            remove_annotations,
            flatten_forms,
        )
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn metadata_label_tr(key: &str) -> String {
    match key {
        "Title" => "Başlık".to_string(),
        "Author" => "Yazar".to_string(),
        "Subject" => "Konu".to_string(),
        "Keywords" => "Anahtar Kelimeler".to_string(),
        "Creator" => "Oluşturan Uygulama".to_string(),
        "Producer" => "PDF Üreticisi".to_string(),
        "CreationDate" => "Oluşturma Tarihi".to_string(),
        "ModDate" => "Son Değiştirme Tarihi".to_string(),
        "Trapped" => "Trapped".to_string(),
        other => other.to_string(),
    }
}

fn inspect_metadata_sync(
    path: &Path,
    password: Option<&str>,
) -> Result<PdfMetadataReport, PdfError> {
    let doc = load_doc_optional_password(path, password)?;
    let mut info_fields = Vec::new();

    if let Ok(info_obj) = doc.trailer.get(b"Info") {
        if let Some(info_dict) = deref_dict(&doc, info_obj) {
            for (k_bytes, val_obj) in info_dict.iter() {
                let key = String::from_utf8_lossy(k_bytes).into_owned();
                if let Some(mut val) = obj_to_string(&doc, val_obj) {
                    if (key == "CreationDate" || key == "ModDate") && !val.trim().is_empty() {
                        val = format_pdf_date(&val);
                    }
                    if !val.trim().is_empty() {
                        info_fields.push(MetadataField {
                            label: metadata_label_tr(&key),
                            key,
                            value: val,
                        });
                    }
                }
            }
        }
    }

    let mut has_xmp_metadata = false;
    let mut has_javascript = false;
    let mut embedded_files_count: u32 = 0;

    if let Ok(catalog) = doc.catalog() {
        has_xmp_metadata = catalog.has(b"Metadata");
        if catalog.has(b"OpenAction") || catalog.has(b"AA") {
            has_javascript = true;
        }
        if let Ok(names_obj) = catalog.get(b"Names") {
            if let Some(names_dict) = deref_dict(&doc, names_obj) {
                if names_dict.has(b"JavaScript") {
                    has_javascript = true;
                }
                if let Ok(ef_obj) = names_dict.get(b"EmbeddedFiles") {
                    if let Some(ef_dict) = deref_dict(&doc, ef_obj) {
                        if let Ok(Object::Array(names_arr)) = ef_dict.get(b"Names") {
                            embedded_files_count = (names_arr.len() / 2).max(1) as u32;
                        } else {
                            embedded_files_count = 1;
                        }
                    } else {
                        embedded_files_count = 1;
                    }
                }
            }
        }
    }

    // Check inline JS actions anywhere in objects
    if !has_javascript {
        for obj in doc.objects.values() {
            if let Ok(dict) = obj.as_dict() {
                if dict
                    .get(b"S")
                    .ok()
                    .and_then(|o| o.as_name().ok())
                    .map_or(false, |n| n == b"JavaScript")
                {
                    has_javascript = true;
                    break;
                }
            }
        }
    }

    // Count annotations, form fields, and signatures
    let mut annotations_count: u32 = 0;
    let mut form_fields_count: u32 = 0;
    let mut signature_count: u32 = 0;

    for obj in doc.objects.values() {
        if let Ok(dict) = obj.as_dict() {
            if let Ok(Object::Name(st)) = dict.get(b"Subtype") {
                if st == b"Widget" {
                    form_fields_count += 1;
                } else if dict.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Annot")
                    || dict.has(b"Rect") && (dict.has(b"Contents") || dict.has(b"C") || st == b"Highlight" || st == b"Text" || st == b"Ink" || st == b"Popup" || st == b"Stamp" || st == b"FreeText")
                {
                    annotations_count += 1;
                }
            }
            let is_sig = dict.get(b"Type").ok().and_then(|o| o.as_name().ok()) == Some(b"Sig")
                || (dict.has(b"ByteRange") && dict.has(b"Contents"));
            if is_sig {
                signature_count += 1;
            }
        }
    }

    Ok(PdfMetadataReport {
        info_fields,
        has_xmp_metadata,
        has_javascript,
        embedded_files_count,
        annotations_count,
        form_fields_count,
        has_signatures: signature_count > 0,
        signature_count,
    })
}

fn sanitize_document_sync(
    input: &Path,
    output: &Path,
    password: Option<&str>,
    remove_annotations: bool,
    flatten_forms: bool,
) -> Result<OpResult, PdfError> {
    crate::pdfutil::validate_output_path(output, &["pdf"])?;
    let mut doc = load_doc_optional_password(input, password)?;

    // 1. Remove trailer /Info and its backing object
    if let Ok(Object::Reference(info_id)) = doc.trailer.get(b"Info").cloned() {
        doc.trailer.remove(b"Info");
        doc.objects.remove(&info_id);
    } else {
        doc.trailer.remove(b"Info");
    }

    // 2. Scrub Catalog metadata, XMP, PieceInfo, SpiderInfo, Perms, Legal, OpenAction, AA, Names (JS/EmbeddedFiles)
    let mut names_ref_id: Option<ObjectId> = None;
    if let Ok(catalog) = doc.catalog_mut() {
        catalog.remove(b"Metadata");
        catalog.remove(b"PieceInfo");
        catalog.remove(b"SpiderInfo");
        catalog.remove(b"Perms");
        catalog.remove(b"Legal");
        catalog.remove(b"OpenAction");
        catalog.remove(b"AA");
        if flatten_forms {
            catalog.remove(b"AcroForm");
        }
        if let Ok(names_obj) = catalog.get_mut(b"Names") {
            match names_obj {
                Object::Dictionary(d) => {
                    d.remove(b"JavaScript");
                    d.remove(b"EmbeddedFiles");
                }
                Object::Reference(id) => {
                    names_ref_id = Some(*id);
                }
                _ => {}
            }
        }
    }
    if let Some(nid) = names_ref_id {
        if let Ok(Object::Dictionary(d)) = doc.get_object_mut(nid) {
            d.remove(b"JavaScript");
            d.remove(b"EmbeddedFiles");
        }
    }

    // 3. Clean page-level metadata, PieceInfo, OpenAction/AA, and optionally annotations
    let page_ids: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page_id in page_ids {
        if let Ok(Object::Dictionary(page_dict)) = doc.get_object_mut(page_id) {
            page_dict.remove(b"Metadata");
            page_dict.remove(b"PieceInfo");
            page_dict.remove(b"AA");
            if remove_annotations {
                page_dict.remove(b"Annots");
            }
        }
    }

    // 4. Replace trailer /ID so no document fingerprint persists
    let new_id = Object::Array(vec![
        Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
        Object::String(random_file_id(), lopdf::StringFormat::Hexadecimal),
    ]);
    doc.trailer.set("ID", new_id);

    let page_count = doc.get_pages().len() as u32;
    doc.prune_objects();
    doc.compress();
    doc.save(output)?;

    let result = OpResult {
        outputs: vec![output.to_string_lossy().into_owned()],
        total_pages: page_count,
        total_size_bytes: std::fs::metadata(output)?.len(),
    };
    drop(doc);
    Ok(result)
}
