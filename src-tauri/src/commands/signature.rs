//! Offline verification of PDF digital signatures (PAdES / PKCS#7).
//!
//! The cryptography is done by Windows itself (crypt32 / bcrypt), so nothing is
//! bundled and nothing is reimplemented here. This module only
//!
//! 1. finds the signature dictionaries,
//! 2. takes the signed byte ranges and the CMS blob from the *raw file*, and
//! 3. translates what CryptoAPI says into a status the UI can show.
//!
//! No step may touch the network: see [`CHAIN_FLAGS`]. Revocation (CRL/OCSP) is
//! deliberately not consulted, and the UI says so.

use crate::commands::security::{deref_dict, format_pdf_date, obj_to_string};
use crate::error::PdfError;
use lopdf::xref::XrefEntry;
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId};
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::{c_void, CStr};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::System::Time::FileTimeToSystemTime;

/// Outcome of the cryptographic check of one signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureStatus {
    /// The signature matches the bytes it covers.
    Valid,
    /// The signature is well formed but the covered bytes were changed.
    Tampered,
    /// Not a genuine signature: broken structure or wrong signature value.
    Invalid,
    /// We cannot tell (unsupported format or algorithm, certificate missing).
    Unverifiable,
}

/// Whether the signer certificate is trusted by *this computer*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainStatus {
    Trusted,
    /// The chain ends in a root (or self-signed certificate) Windows does not trust.
    UntrustedRoot,
    /// An issuer certificate is neither embedded nor installed.
    IncompleteChain,
    /// Trusted issuer, but outside the certificate's validity period today.
    Expired,
    /// Trusted issuer, but the certificate was not issued for signing documents.
    WrongUsage,
    /// Any other chain error, e.g. explicitly distrusted by Windows.
    Untrusted,
    /// Not evaluated because the signature itself is not valid.
    NotChecked,
}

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
    /// `/ByteRange` is well formed. Says nothing about authenticity: use `status`.
    pub byte_range_valid: bool,
    pub covers_whole_document: bool,
    pub status: SignatureStatus,
    pub chain_status: ChainStatus,
    /// Turkish explanation of a status other than plain "valid".
    pub status_detail: Option<String>,
    /// The document digest is SHA-1 or older, for which forgeries are practical.
    pub weak_digest: bool,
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
        // Parse and verify the very same bytes; the file may change on disk.
        let raw = std::fs::read(&input)?;
        verify_signatures(&raw, password.as_deref())
    })
    .await
    .map_err(|e| PdfError::TaskJoin(e.to_string()))?
}

fn load_document(raw: &[u8], password: Option<&str>) -> Result<Document, PdfError> {
    if let Some(pw) = password.filter(|p| !p.is_empty()) {
        return Document::load_mem_with_options(raw, LoadOptions::with_password(pw))
            .map_err(|_| PdfError::WrongPassword);
    }
    let doc = Document::load_mem(raw)?;
    if doc.is_encrypted() {
        return Document::load_mem_with_options(raw, LoadOptions::with_password(""))
            .map_err(|_| PdfError::Encrypted);
    }
    Ok(doc)
}

// ============================================================================
// Locating signatures and their signed bytes
// ============================================================================

struct Candidate<'a> {
    field_name: String,
    /// The indirect object that contains the signature dictionary.
    object_id: ObjectId,
    dict: &'a Dictionary,
}

fn name_is(dict: &Dictionary, key: &[u8], expected: &[u8]) -> bool {
    dict.get(key).and_then(Object::as_name).is_ok_and(|n| n == expected)
}

fn find_signatures(doc: &Document) -> Vec<Candidate<'_>> {
    let mut found = Vec::new();
    let mut seen = HashSet::<ObjectId>::new();

    // Signature form fields first, because they carry a readable name.
    for (&id, obj) in &doc.objects {
        let Ok(field) = obj.as_dict() else { continue };
        if !name_is(field, b"FT", b"Sig") {
            continue;
        }
        let Ok(value) = field.get(b"V") else { continue };
        let object_id = value.as_reference().unwrap_or(id);
        let Some(dict) = deref_dict(doc, value) else { continue };
        if seen.insert(object_id) {
            let field_name = field
                .get(b"T")
                .ok()
                .and_then(|o| obj_to_string(doc, o))
                .unwrap_or_else(|| format!("İmza Alanı ({}:{})", id.0, id.1));
            found.push(Candidate { field_name, object_id, dict });
        }
    }

    // Then signature dictionaries no /FT /Sig field points at.
    for (&id, obj) in &doc.objects {
        let Ok(dict) = obj.as_dict() else { continue };
        let looks_signed = name_is(dict, b"Type", b"Sig")
            || name_is(dict, b"Type", b"DocTimeStamp")
            || (dict.has(b"ByteRange") && dict.has(b"Contents"));
        if looks_signed && seen.insert(id) {
            let field_name = format!("Sayısal İmza #{}", found.len() + 1);
            found.push(Candidate { field_name, object_id: id, dict });
        }
    }
    found
}

/// The two byte ranges a signature covers and its decoded CMS blob.
struct SignedRanges<'a> {
    parts: [&'a [u8]; 2],
    cms: Vec<u8>,
    covers_whole_document: bool,
}

/// Slices the signed ranges out of the raw file. The only bytes allowed to stay
/// unsigned are the `<hex>` string itself, otherwise content could be smuggled
/// into the gap ("signature wrapping").
fn signed_ranges<'a>(
    doc: &Document,
    candidate: &Candidate,
    raw: &'a [u8],
) -> Result<SignedRanges<'a>, &'static str> {
    const MALFORMED: &str = "İmzanın kapsadığı bayt aralığı (ByteRange) eksik veya hatalı.";
    let array = candidate
        .dict
        .get(b"ByteRange")
        .and_then(|o| doc.dereference(o))
        .and_then(|(_, o)| o.as_array())
        .map_err(|_| MALFORMED)?;
    let numbers: Vec<usize> = array
        .iter()
        .filter_map(|o| usize::try_from(o.as_i64().ok()?).ok())
        .collect();
    let (&[0, gap_start, gap_end, tail_len], 4) = (numbers.as_slice(), array.len()) else {
        return Err(MALFORMED);
    };
    let end = gap_end.checked_add(tail_len).ok_or(MALFORMED)?;
    if gap_start == 0 || gap_end <= gap_start || tail_len == 0 {
        return Err(MALFORMED);
    }
    if end > raw.len() {
        return Err("Dosya, imzanın kapsadığı bölümden daha kısa; bir kısmı eksik.");
    }

    // The dictionary we parsed must itself lie in the signed part. Otherwise a
    // later revision could reuse an old signature with a new reason or date.
    let header = raw.windows(5).position(|w| w == b"%PDF-").unwrap_or(0);
    let signed_dictionary = matches!(
        doc.reference_table.get(candidate.object_id.0),
        Some(XrefEntry::Normal { offset, .. }) if header + (*offset as usize) < gap_start
    );
    if !signed_dictionary {
        return Err("İmza sözlüğü, imzanın kapsadığı bölümün dışında.");
    }

    let cms = decode_hex_string(&raw[gap_start..gap_end])
        .ok_or("İmzasız bırakılan bölümde imza verisinden başka içerik var.")?;
    Ok(SignedRanges {
        parts: [&raw[..gap_start], &raw[gap_end..end]],
        cms,
        covers_whole_document: end == raw.len(),
    })
}

/// Decodes a string that is exactly `<hex digits>`, nothing before, between or after.
fn decode_hex_string(gap: &[u8]) -> Option<Vec<u8>> {
    let digits = gap.strip_prefix(b"<")?.strip_suffix(b">")?;
    let nibble = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    digits
        .chunks(2)
        // PDF pads an odd number of digits with a final zero.
        .map(|pair| Some(nibble(pair[0])? << 4 | nibble(*pair.get(1).unwrap_or(&b'0'))?))
        .collect()
}

/// Length of the BER element at the start of `data`, header included. Used to
/// drop the zero padding after the CMS blob. Indefinite lengths are resolved by
/// walking the children up to the end-of-contents marker.
fn ber_element_len(data: &[u8], max_depth: u8) -> Option<usize> {
    if data.first()? & 0x1F == 0x1F {
        return None; // multi-byte tags never occur in CMS
    }
    match *data.get(1)? {
        0x80 => {
            let depth = max_depth.checked_sub(1)?;
            let mut pos = 2;
            loop {
                let rest = data.get(pos..)?;
                if rest.starts_with(&[0, 0]) {
                    return Some(pos + 2);
                }
                pos += ber_element_len(rest, depth)?;
            }
        }
        _ => read_der_tlv(data).map(|tlv| data.len() - tlv.rest.len()),
    }
}

// ============================================================================
// Windows CryptoAPI
// ============================================================================

const ENCODING: u32 = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;

/// PDFKit promises zero network access. By default Windows downloads missing
/// issuers (AIA) and new root certificates while building a chain, so all of
/// that is switched off and only what is already on this machine counts. No
/// revocation flag is set either: those would fetch CRLs and OCSP responses.
const CHAIN_FLAGS: u32 = CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL
    | CERT_CHAIN_DISABLE_AIA
    | CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE;

/// PDF allows one signer per signature. A few more are tolerated, but every
/// signer means hashing the whole file again, so a crafted file gets no more.
const MAX_SIGNERS: u32 = 16;

/// Longest run of bytes handed to Windows at once (its lengths are 32-bit).
const MAX_CHUNK: usize = 1 << 30;

const WEAK_DIGESTS: [&str; 4] = [
    "1.3.14.3.2.26",      // SHA-1
    "1.2.840.113549.2.5", // MD5
    "1.2.840.113549.2.4", // MD4
    "1.2.840.113549.2.2", // MD2
];

/// A CryptoAPI object that is released on every return path.
struct Owned<T> {
    ptr: *mut T,
    free: unsafe fn(*mut T),
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: `ptr` came from CryptoAPI, is owned by us and `free` is its
            // matching release function.
            unsafe { (self.free)(self.ptr) }
        }
    }
}

type Message = Owned<c_void>;
type Store = Owned<c_void>;
type Cert = Owned<CERT_CONTEXT>;

fn owned_message(ptr: *mut c_void) -> Message {
    unsafe fn free(ptr: *mut c_void) {
        CryptMsgClose(ptr);
    }
    Owned { ptr, free }
}

fn owned_store(ptr: HCERTSTORE) -> Store {
    unsafe fn free(ptr: HCERTSTORE) {
        CertCloseStore(ptr, 0);
    }
    Owned { ptr, free }
}

fn owned_cert(ptr: *mut CERT_CONTEXT) -> Cert {
    unsafe fn free(ptr: *mut CERT_CONTEXT) {
        CertFreeCertificateContext(ptr);
    }
    Owned { ptr, free }
}

impl Cert {
    fn der(&self) -> Option<&[u8]> {
        // SAFETY: a non-null CERT_CONTEXT points at `cbCertEncoded` bytes that
        // live as long as the context, which `self` keeps alive.
        unsafe {
            let context = self.ptr.as_ref()?;
            Some(std::slice::from_raw_parts(context.pbCertEncoded, context.cbCertEncoded as usize))
        }
    }

    /// Extended key usages listed in the certificate; empty means unrestricted.
    fn enhanced_key_usages(&self) -> Vec<String> {
        let flags = CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG;
        let mut len = 0u32;
        // SAFETY: standard two-call pattern. The buffer is u64-aligned, at least
        // `len` bytes long and outlives the strings read from it.
        unsafe {
            if CertGetEnhancedKeyUsage(self.ptr, flags, null_mut(), &mut len) == 0 {
                return Vec::new();
            }
            let mut buffer = vec![0u64; (len as usize).div_ceil(8).max(2)];
            let usage = buffer.as_mut_ptr().cast::<CTL_USAGE>();
            if CertGetEnhancedKeyUsage(self.ptr, flags, usage, &mut len) == 0 {
                return Vec::new();
            }
            (0..(*usage).cUsageIdentifier as usize)
                .map(|i| oid_string(*(*usage).rgpszUsageIdentifier.add(i)))
                .collect()
        }
    }
}

/// # Safety
/// `oid` must be null or a NUL-terminated string.
unsafe fn oid_string(oid: *const u8) -> String {
    if oid.is_null() {
        return String::new();
    }
    CStr::from_ptr(oid.cast()).to_string_lossy().into_owned()
}

/// Error code of the CryptoAPI call that just failed.
fn last_error() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// A decoded CMS SignedData message and the certificates embedded in it.
struct SignedMessage {
    message: Message,
    certificates: Store,
}

struct Signer {
    digest_oid: String,
    has_signed_attributes: bool,
    /// Null when the signer certificate is not embedded.
    certificate: Cert,
}

impl SignedMessage {
    fn open(cms: &[u8]) -> Option<Self> {
        let len = u32::try_from(cms.len()).ok()?;
        // SAFETY: `cms` is valid for `len` bytes, null is documented as allowed
        // for the optional arguments, and the store keeps its own reference to
        // the message handle.
        unsafe {
            let message = owned_message(CryptMsgOpenToDecode(ENCODING, 0, 0, 0, null(), null()));
            if message.ptr.is_null() || CryptMsgUpdate(message.ptr, cms.as_ptr(), len, 1) == 0 {
                return None;
            }
            let certificates =
                owned_store(CertOpenStore(CERT_STORE_PROV_MSG, ENCODING, 0, 0, message.ptr));
            let opened = Self { message, certificates };
            (!opened.certificates.ptr.is_null() && opened.number(CMSG_TYPE_PARAM)? == CMSG_SIGNED)
                .then_some(opened)
        }
    }

    /// Reads a message parameter into u64-aligned memory, so that the structure
    /// it may contain can be read in place. Also returns the length in bytes.
    fn param(&self, kind: u32, index: u32) -> Option<(Vec<u64>, usize)> {
        let mut len = 0u32;
        // SAFETY: two-call pattern; the buffer holds at least `len` bytes.
        unsafe {
            if CryptMsgGetParam(self.message.ptr, kind, index, null_mut(), &mut len) == 0 {
                return None;
            }
            let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
            if CryptMsgGetParam(self.message.ptr, kind, index, buffer.as_mut_ptr().cast(), &mut len) == 0 {
                return None;
            }
            Some((buffer, len as usize))
        }
    }

    fn number(&self, kind: u32) -> Option<u32> {
        let (buffer, _) = self.param(kind, 0)?;
        Some(*buffer.first()? as u32)
    }

    /// Whether the message carries its own content next to the signature.
    fn has_content(&self) -> bool {
        self.param(CMSG_CONTENT_PARAM, 0).is_some_and(|(_, len)| len > 0)
    }

    fn signer(&self, index: u32) -> Option<Signer> {
        let (info, info_len) = self.param(CMSG_SIGNER_INFO_PARAM, index)?;
        if info_len < std::mem::size_of::<CMSG_SIGNER_INFO>() {
            return None;
        }
        // SAFETY: CryptoAPI filled the aligned buffer with a CMSG_SIGNER_INFO
        // whose pointers refer to the same, still living buffer.
        let (digest_oid, has_signed_attributes) = unsafe {
            let info = &*info.as_ptr().cast::<CMSG_SIGNER_INFO>();
            (oid_string(info.HashAlgorithm.pszObjId), info.AuthAttrs.cAttr > 0)
        };
        let certificate = match self.param(CMSG_SIGNER_CERT_INFO_PARAM, index) {
            // SAFETY: as above, the buffer holds a CERT_INFO naming the signer.
            Some((id, len)) if len >= std::mem::size_of::<CERT_INFO>() => unsafe {
                CertGetSubjectCertificateFromStore(self.certificates.ptr, ENCODING, id.as_ptr().cast())
            },
            _ => null_mut(),
        };
        Some(Signer { digest_oid, has_signed_attributes, certificate: owned_cert(certificate) })
    }
}

/// Uses the signer certificate embedded in the message (no callback).
fn verify_para() -> CRYPT_VERIFY_MESSAGE_PARA {
    CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: std::mem::size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
        dwMsgAndCertEncodingType: ENCODING,
        hCryptProv: 0,
        pfnGetSignerCertificate: None,
        pvGetArg: null_mut(),
    }
}

/// Verifies one signer of a detached signature over `parts`. Returns the
/// certificate whose key verified the signature, or the CryptoAPI error.
fn verify_detached(cms: &[u8], signer: u32, parts: &[&[u8]; 2]) -> Result<Cert, i32> {
    let chunks: Vec<&[u8]> = parts.iter().flat_map(|part| part.chunks(MAX_CHUNK)).collect();
    let pointers: Vec<*const u8> = chunks.iter().map(|c| c.as_ptr()).collect();
    let lengths: Vec<u32> = chunks.iter().map(|c| c.len() as u32).collect();
    let mut cert = owned_cert(null_mut());
    // SAFETY: the two arrays have `chunks.len()` entries describing slices that
    // are alive for the whole call; `cert` receives an owned context.
    let ok = unsafe {
        CryptVerifyDetachedMessageSignature(
            &verify_para(),
            signer,
            cms.as_ptr(),
            cms.len() as u32,
            chunks.len() as u32,
            pointers.as_ptr(),
            lengths.as_ptr(),
            &mut cert.ptr,
        )
    };
    if ok == 0 { Err(last_error()) } else { Ok(cert) }
}

/// Verifies one signer of an adbe.pkcs7.sha1 signature: the message must
/// encapsulate exactly the SHA-1 digest of the signed ranges.
fn verify_encapsulated_sha1(cms: &[u8], signer: u32, parts: &[&[u8]; 2]) -> Result<Cert, i32> {
    let mut content = [0u8; 64];
    let mut len = content.len() as u32;
    let mut cert = owned_cert(null_mut());
    // SAFETY: `content` is writable for `len` bytes; longer content makes the
    // call fail instead of overflowing.
    let ok = unsafe {
        CryptVerifyMessageSignature(
            &verify_para(),
            signer,
            cms.as_ptr(),
            cms.len() as u32,
            content.as_mut_ptr(),
            &mut len,
            &mut cert.ptr,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    let digest = sha1(parts).ok_or(NTE_FAIL)?;
    if content.get(..len as usize) == Some(&digest[..]) {
        Ok(cert)
    } else {
        Err(CRYPT_E_HASH_VALUE)
    }
}

fn sha1(parts: &[&[u8]; 2]) -> Option<[u8; 20]> {
    let mut hash: BCRYPT_HASH_HANDLE = null_mut();
    let mut digest = [0u8; 20];
    // SAFETY: the hash object is created, fed with live slices and destroyed
    // here; `digest` has the size of a SHA-1 value.
    unsafe {
        if BCryptCreateHash(BCRYPT_SHA1_ALG_HANDLE, &mut hash, null_mut(), 0, null(), 0, 0) != 0 {
            return None;
        }
        let ok = parts
            .iter()
            .flat_map(|part| part.chunks(MAX_CHUNK))
            .all(|chunk| BCryptHashData(hash, chunk.as_ptr(), chunk.len() as u32, 0) == 0)
            && BCryptFinishHash(hash, digest.as_mut_ptr(), 20, 0) == 0;
        BCryptDestroyHash(hash);
        ok.then_some(digest)
    }
}

struct Timestamp {
    certificate: Cert,
    digest_oid: String,
    time: Option<String>,
}

/// Verifies an RFC 3161 token over the signed ranges.
fn verify_timestamp(cms: &[u8], parts: &[&[u8]; 2]) -> Result<Timestamp, i32> {
    unsafe fn free(ptr: *mut CRYPT_TIMESTAMP_CONTEXT) {
        CryptMemFree(ptr.cast());
    }
    // This API only accepts one contiguous buffer.
    let data = parts.concat();
    let data_len = u32::try_from(data.len()).map_err(|_| NTE_NOT_SUPPORTED)?;
    let mut context = Owned { ptr: null_mut(), free };
    let mut certificate = owned_cert(null_mut());
    let mut store = owned_store(null_mut());
    // SAFETY: input buffers match their lengths; the three outputs are owned
    // and released by their wrappers.
    let ok = unsafe {
        CryptVerifyTimeStampSignature(
            cms.as_ptr(),
            cms.len() as u32,
            data.as_ptr(),
            data_len,
            null_mut(),
            &mut context.ptr,
            &mut certificate.ptr,
            &mut store.ptr,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    // SAFETY: on success the context points at a complete CRYPT_TIMESTAMP_INFO
    // inside the same allocation.
    let (digest_oid, time) = unsafe {
        let info = context.ptr.as_ref().and_then(|c| c.pTimeStamp.as_ref()).ok_or(NTE_FAIL)?;
        (oid_string(info.HashAlgorithm.pszObjId), format_filetime(&info.ftTime))
    };
    Ok(Timestamp { certificate, digest_oid, time })
}

fn format_filetime(time: &FILETIME) -> Option<String> {
    let mut t = SYSTEMTIME::default();
    // SAFETY: both arguments are valid references.
    (unsafe { FileTimeToSystemTime(time, &mut t) } != 0).then(|| {
        format!("{:02}.{:02}.{} {:02}:{:02} (UTC)", t.wDay, t.wMonth, t.wYear, t.wHour, t.wMinute)
    })
}

/// Builds the certificate chain with local data only and judges it as of today.
/// `engine` is null for the normal Windows trust stores.
fn check_chain(cert: &Cert, embedded: &Store, is_timestamp: bool, engine: HCERTCHAINENGINE) -> ChainStatus {
    unsafe fn free(ptr: *mut CERT_CHAIN_CONTEXT) {
        CertFreeCertificateChain(ptr);
    }
    let mut usage = [szOID_PKIX_KP_TIMESTAMP_SIGNING.cast_mut()];
    let mut para = CERT_CHAIN_PARA {
        cbSize: std::mem::size_of::<CERT_CHAIN_PARA>() as u32,
        ..Default::default()
    };
    if is_timestamp {
        para.RequestedUsage.dwType = USAGE_MATCH_TYPE_AND;
        para.RequestedUsage.Usage.cUsageIdentifier = 1;
        para.RequestedUsage.Usage.rgpszUsageIdentifier = usage.as_mut_ptr();
    }
    let mut chain = Owned { ptr: null_mut(), free };
    // SAFETY: certificate, store and `para` (including `usage`) outlive the
    // call; `chain` receives an owned context that is only read on success.
    let errors = unsafe {
        let ok = CertGetCertificateChain(
            engine,
            cert.ptr,
            null(),
            embedded.ptr,
            &para,
            CHAIN_FLAGS,
            null(),
            &mut chain.ptr,
        );
        match chain.ptr.as_ref() {
            Some(chain) if ok != 0 => chain.TrustStatus.dwErrorStatus,
            _ => return ChainStatus::Untrusted,
        }
    };
    match classify_chain(errors) {
        ChainStatus::Trusted if !is_timestamp && !may_sign_documents(&cert.enhanced_key_usages()) => {
            ChainStatus::WrongUsage
        }
        status => status,
    }
}

/// Condenses CERT_TRUST_* error bits, most fundamental problem first. Anything
/// unknown counts as untrusted.
fn classify_chain(errors: u32) -> ChainStatus {
    let time = CERT_TRUST_IS_NOT_TIME_VALID | CERT_TRUST_IS_NOT_TIME_NESTED;
    let expected = time
        | CERT_TRUST_IS_PARTIAL_CHAIN
        | CERT_TRUST_IS_UNTRUSTED_ROOT
        | CERT_TRUST_IS_NOT_VALID_FOR_USAGE;
    if errors & !expected != 0 {
        ChainStatus::Untrusted
    } else if errors & CERT_TRUST_IS_PARTIAL_CHAIN != 0 {
        ChainStatus::IncompleteChain
    } else if errors & CERT_TRUST_IS_UNTRUSTED_ROOT != 0 {
        ChainStatus::UntrustedRoot
    } else if errors & CERT_TRUST_IS_NOT_VALID_FOR_USAGE != 0 {
        ChainStatus::WrongUsage
    } else if errors & time != 0 {
        ChainStatus::Expired
    } else {
        ChainStatus::Trusted
    }
}

/// Windows trusts every web server CA, so without this check anybody with a
/// free TLS certificate could produce a "trusted" document signature.
fn may_sign_documents(usages: &[String]) -> bool {
    const SERVER_AUTH: &str = "1.3.6.1.5.5.7.3.1";
    const SIGNING: [&str; 5] = [
        "2.5.29.37.0",              // any usage
        "1.3.6.1.5.5.7.3.4",        // e-mail protection
        "1.3.6.1.5.5.7.3.36",       // document signing (RFC 9336)
        "1.3.6.1.4.1.311.10.3.12",  // document signing (Microsoft)
        "1.2.840.113583.1.1.5",     // PDF signing (Adobe)
    ];
    !usages.iter().any(|u| u == SERVER_AUTH) || usages.iter().any(|u| SIGNING.contains(&u.as_str()))
}

// ============================================================================
// Putting it together
// ============================================================================

struct Verdict {
    status: SignatureStatus,
    chain_status: ChainStatus,
    detail: Option<String>,
    weak_digest: bool,
    certificate: Option<ParsedCert>,
    /// Trustworthy time from a document timestamp.
    timestamp: Option<String>,
}

impl Verdict {
    fn failed(status: SignatureStatus, detail: impl Into<String>) -> Self {
        Self {
            status,
            chain_status: ChainStatus::NotChecked,
            detail: Some(detail.into()),
            weak_digest: false,
            certificate: None,
            timestamp: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Detached,
    EncapsulatedSha1,
    Timestamp,
}

impl Format {
    fn from_sub_filter(sub_filter: &str) -> Option<Self> {
        match sub_filter {
            "adbe.pkcs7.detached" | "ETSI.CAdES.detached" => Some(Self::Detached),
            "adbe.pkcs7.sha1" => Some(Self::EncapsulatedSha1),
            "ETSI.RFC3161" => Some(Self::Timestamp),
            _ => None,
        }
    }
}

/// Explains a failed verification. Only errors that prove something is wrong
/// make a signature invalid; all others mean we could not tell.
fn classify_failure(code: i32, has_signed_attributes: bool) -> (SignatureStatus, String) {
    const CHANGED: &str = "Belgenin içeriği, imzalanan içerikle eşleşmiyor.";
    match code {
        // NTE_BAD_HASH is what the timestamp API reports for a digest mismatch.
        CRYPT_E_HASH_VALUE | NTE_BAD_HASH => (SignatureStatus::Tampered, CHANGED.into()),
        // Without signed attributes the document digest is signed directly, so a
        // changed document surfaces as a wrong signature value.
        NTE_BAD_SIGNATURE | STATUS_INVALID_SIGNATURE if !has_signed_attributes => {
            (SignatureStatus::Tampered, CHANGED.into())
        }
        NTE_BAD_SIGNATURE | STATUS_INVALID_SIGNATURE => (
            SignatureStatus::Invalid,
            "İmza değeri, imzalayanın sertifikasıyla eşleşmiyor.".into(),
        ),
        CRYPT_E_AUTH_ATTR_MISSING | CRYPT_E_ATTRIBUTES_MISSING => (
            SignatureStatus::Invalid,
            "İmza, belgenin içeriğine bağlanmamış (belge özeti eksik).".into(),
        ),
        CRYPT_E_NO_SIGNER | CRYPT_E_SIGNER_NOT_FOUND | CRYPT_E_UNEXPECTED_MSG_TYPE
        | CRYPT_E_INVALID_MSG_TYPE | CRYPT_E_MSG_ERROR => {
            (SignatureStatus::Invalid, "İmza verisinin yapısı hatalı.".into())
        }
        CRYPT_E_NOT_FOUND => (
            SignatureStatus::Unverifiable,
            "İmzalayanın sertifikası belgeye eklenmemiş.".into(),
        ),
        CRYPT_E_UNKNOWN_ALGO | NTE_BAD_ALGID | NTE_NOT_SUPPORTED => (
            SignatureStatus::Unverifiable,
            "İmzada Windows'un desteklemediği bir algoritma kullanılmış.".into(),
        ),
        // ASN.1 decoder errors (CRYPT_E_OSS_ERROR .. CRYPT_E_ASN1_*).
        _ if (0x8009_3000..0x8009_3200).contains(&(code as u32)) => {
            (SignatureStatus::Invalid, "İmza verisi bozuk.".into())
        }
        _ => (
            SignatureStatus::Unverifiable,
            format!("Windows bu imzayı denetleyemedi (hata 0x{code:08X})."),
        ),
    }
}

fn verify_cms(format: Format, ranges: &SignedRanges) -> Verdict {
    use SignatureStatus::*;
    let Some(len) = ber_element_len(&ranges.cms, 32) else {
        return Verdict::failed(Invalid, "İmza verisi boş veya bozuk.");
    };
    let cms = &ranges.cms[..len];
    let Some(message) = SignedMessage::open(cms) else {
        return Verdict::failed(Invalid, "İmza verisi boş veya bozuk.");
    };
    // A detached signature must sign the document, not content of its own.
    if format == Format::Detached && message.has_content() {
        return Verdict::failed(Invalid, "İmza, bu belge yerine başka bir içeriği imzalıyor.");
    }
    let signers = message.number(CMSG_SIGNER_COUNT_PARAM).unwrap_or(0);
    if signers == 0 || (format == Format::Timestamp && signers != 1) {
        return Verdict::failed(Invalid, "İmza verisinde geçerli bir imzalayan yok.");
    }
    if signers > MAX_SIGNERS {
        return Verdict::failed(Unverifiable, "Tek imzada beklenenden çok fazla imzalayan var.");
    }

    // The signature is as good as its worst signer; report the first problem.
    let mut result: Option<Verdict> = None;
    for index in 0..signers {
        let verdict = verify_signer(format, cms, &message, index, &ranges.parts);
        if verdict.status != Valid {
            return verdict;
        }
        match &mut result {
            None => result = Some(verdict),
            Some(first) => {
                first.weak_digest |= verdict.weak_digest;
                if first.chain_status == ChainStatus::Trusted {
                    first.chain_status = verdict.chain_status;
                }
            }
        }
    }
    result.unwrap_or_else(|| Verdict::failed(Invalid, "İmza verisinde geçerli bir imzalayan yok."))
}

fn verify_signer(format: Format, cms: &[u8], message: &SignedMessage, index: u32, parts: &[&[u8]; 2]) -> Verdict {
    let Some(signer) = message.signer(index) else {
        return Verdict::failed(SignatureStatus::Invalid, "İmza verisinin yapısı hatalı.");
    };
    let mut weak_digest = WEAK_DIGESTS.contains(&signer.digest_oid.as_str());
    let mut timestamp = None;
    let verified = match format {
        Format::Detached => verify_detached(cms, index, parts),
        Format::EncapsulatedSha1 => {
            weak_digest = true;
            verify_encapsulated_sha1(cms, index, parts)
        }
        Format::Timestamp => verify_timestamp(cms, parts).map(|token| {
            weak_digest |= WEAK_DIGESTS.contains(&token.digest_oid.as_str());
            timestamp = token.time;
            token.certificate
        }),
    };
    match verified {
        // Judge the certificate that actually verified the signature.
        Ok(cert) => Verdict {
            status: SignatureStatus::Valid,
            chain_status: check_chain(&cert, &message.certificates, format == Format::Timestamp, null_mut()),
            detail: None,
            weak_digest,
            certificate: cert.der().and_then(parse_x509_cert),
            timestamp,
        },
        Err(code) => {
            let (status, detail) = classify_failure(code, signer.has_signed_attributes);
            Verdict {
                weak_digest,
                certificate: signer.certificate.der().and_then(parse_x509_cert),
                ..Verdict::failed(status, detail)
            }
        }
    }
}

fn verify_signatures(raw: &[u8], password: Option<&str>) -> Result<SignatureVerificationResult, PdfError> {
    let doc = load_document(raw, password)?;
    let signatures: Vec<SignatureInfo> = find_signatures(&doc)
        .iter()
        .map(|candidate| inspect_signature(&doc, candidate, raw))
        .collect();
    Ok(SignatureVerificationResult {
        has_signatures: !signatures.is_empty(),
        signatures,
    })
}

fn inspect_signature(doc: &Document, candidate: &Candidate, raw: &[u8]) -> SignatureInfo {
    let text = |key: &[u8]| {
        candidate
            .dict
            .get(key)
            .ok()
            .and_then(|o| obj_to_string(doc, o))
            .filter(|s| !s.trim().is_empty())
    };
    let sub_filter = text(b"SubFilter").unwrap_or_else(|| "Bilinmiyor".to_string());
    let lower = sub_filter.to_ascii_lowercase();
    let is_pades = lower == "etsi.rfc3161" || lower.contains("cades") || lower.contains("pades");

    let ranges = signed_ranges(doc, candidate, raw);
    let verdict = match (Format::from_sub_filter(&sub_filter), &ranges) {
        (None, _) => Verdict::failed(
            SignatureStatus::Unverifiable,
            format!("Bu imza biçimi desteklenmiyor ({sub_filter})."),
        ),
        (Some(_), Err(reason)) => Verdict::failed(SignatureStatus::Invalid, *reason),
        (Some(format), Ok(ranges)) => verify_cms(format, ranges),
    };

    let certificate = verdict.certificate.as_ref();
    SignatureInfo {
        field_name: candidate.field_name.clone(),
        signer_name: certificate
            .and_then(|c| c.subject.display())
            .or_else(|| text(b"Name"))
            .unwrap_or_else(|| "Bilinmeyen İmza Sahibi".to_string()),
        issuer_name: certificate
            .and_then(|c| c.issuer.display())
            .unwrap_or_else(|| "Sertifika Sağlayıcısı Okunamadı".to_string()),
        serial_number: certificate.map(|c| c.subject.serial.clone().unwrap_or_else(|| c.serial_hex.clone())),
        signing_time: verdict.timestamp.or_else(|| text(b"M").map(|s| format_pdf_date(&s))),
        reason: text(b"Reason"),
        location: text(b"Location"),
        sub_filter,
        is_pades,
        byte_range_valid: ranges.is_ok(),
        covers_whole_document: ranges.is_ok_and(|r| r.covers_whole_document),
        status: verdict.status,
        chain_status: verdict.chain_status,
        status_detail: verdict.detail,
        weak_digest: verdict.weak_digest,
    }
}

// ============================================================================
// X.509 names for display
// ============================================================================

// Minimal safe ASN.1 DER TLV parser, enough to read names out of a certificate.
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

#[derive(Default)]
struct ParsedName {
    cn: Option<String>,
    org: Option<String>,
    serial: Option<String>,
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
    let issuer = parse_x509_name(issuer_tlv.content);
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
    let subject = parse_x509_name(subject_tlv.content);

    Some(ParsedCert {
        serial_hex,
        issuer,
        subject,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SELF_SIGNED: &[u8] = include_bytes!("../../tests/fixtures/signed_valid.pdf.bin");

    /// A chain engine whose only trusted root is `cert`. It lives in memory; the
    /// Windows certificate stores are not modified.
    fn engine_trusting(cert: &Cert) -> Owned<c_void> {
        unsafe fn free(ptr: HCERTCHAINENGINE) {
            CertFreeCertificateChainEngine(ptr);
        }
        let mut engine = Owned { ptr: null_mut(), free };
        // SAFETY: the engine keeps its own reference to the in-memory store.
        unsafe {
            let roots = owned_store(CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, null()));
            assert_ne!(
                CertAddCertificateContextToStore(roots.ptr, cert.ptr, CERT_STORE_ADD_ALWAYS, null_mut()),
                0
            );
            let config = CERT_CHAIN_ENGINE_CONFIG {
                cbSize: std::mem::size_of::<CERT_CHAIN_ENGINE_CONFIG>() as u32,
                hExclusiveRoot: roots.ptr,
                ..Default::default()
            };
            assert_ne!(CertCreateCertificateChainEngine(&config, &mut engine.ptr), 0);
        }
        engine
    }

    #[test]
    fn chain_is_trusted_only_when_the_root_is() {
        let doc = load_document(SELF_SIGNED, None).unwrap();
        let ranges = signed_ranges(&doc, &find_signatures(&doc)[0], SELF_SIGNED).unwrap_or_else(|e| panic!("{e}"));
        let cms = &ranges.cms[..ber_element_len(&ranges.cms, 32).unwrap()];
        let message = SignedMessage::open(cms).unwrap();
        let cert = verify_detached(cms, 0, &ranges.parts).unwrap_or_else(|e| panic!("{e:08X}"));
        let engine = engine_trusting(&cert);

        let status = |timestamp, engine| check_chain(&cert, &message.certificates, timestamp, engine);
        assert_eq!(status(false, null_mut()), ChainStatus::UntrustedRoot);
        assert_eq!(status(false, engine.ptr), ChainStatus::Trusted);
    }

    #[test]
    fn chain_errors_are_ranked() {
        assert_eq!(classify_chain(0), ChainStatus::Trusted);
        assert_eq!(classify_chain(CERT_TRUST_IS_NOT_TIME_VALID), ChainStatus::Expired);
        assert_eq!(
            classify_chain(CERT_TRUST_IS_NOT_TIME_VALID | CERT_TRUST_IS_UNTRUSTED_ROOT),
            ChainStatus::UntrustedRoot
        );
        assert_eq!(classify_chain(CERT_TRUST_IS_PARTIAL_CHAIN), ChainStatus::IncompleteChain);
        assert_eq!(classify_chain(CERT_TRUST_IS_NOT_VALID_FOR_USAGE), ChainStatus::WrongUsage);
        assert_eq!(classify_chain(CERT_TRUST_IS_EXPLICIT_DISTRUST), ChainStatus::Untrusted);
        assert_eq!(classify_chain(CERT_TRUST_IS_NOT_SIGNATURE_VALID), ChainStatus::Untrusted);
    }

    #[test]
    fn web_server_certificates_may_not_sign_documents() {
        let usages = |oids: &[&str]| oids.iter().map(|o| o.to_string()).collect::<Vec<_>>();
        assert!(may_sign_documents(&[]));
        assert!(may_sign_documents(&usages(&["1.3.6.1.5.5.7.3.4"])));
        assert!(!may_sign_documents(&usages(&["1.3.6.1.5.5.7.3.1"])));
        assert!(!may_sign_documents(&usages(&["1.3.6.1.5.5.7.3.1", "1.3.6.1.5.5.7.3.2"])));
    }

    #[test]
    fn hex_string_must_fill_the_gap() {
        assert_eq!(decode_hex_string(b"<30aF>"), Some(vec![0x30, 0xAF]));
        assert_eq!(decode_hex_string(b"<301>"), Some(vec![0x30, 0x10]));
        for bad in [&b"<30> "[..], b" <30>", b"<3 0>", b"<30><30>", b"<30", b"30>", b"<", b""] {
            assert_eq!(decode_hex_string(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn padding_is_cut_at_the_element_end() {
        assert_eq!(ber_element_len(&[0x30, 0x02, 1, 2, 0, 0], 4), Some(4));
        // Indefinite length with a nested indefinite child.
        assert_eq!(ber_element_len(&[0x30, 0x80, 0x30, 0x80, 0x02, 1, 0, 0, 0, 0, 0, 0, 0], 4), Some(11));
        assert_eq!(ber_element_len(&[0; 64], 4), None);
        assert_eq!(ber_element_len(&[0x30, 0x84, 0xFF, 0xFF, 0xFF, 0xFF], 4), None);
        assert_eq!(ber_element_len(&[0x30, 0x80].repeat(1000), 32), None);
        assert_eq!(ber_element_len(&[], 4), None);
    }
}
