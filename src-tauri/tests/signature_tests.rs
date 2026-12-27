//! Signature verification against PDFs that were really signed with throwaway
//! certificates (see `fixtures/generate_signature_fixtures.ps1`). Variants that
//! need no private key are derived here from the raw fixture bytes.

use pdfkit_lib::commands::signature::{
    verify_pdf_signatures, ChainStatus, SignatureInfo, SignatureStatus, SignatureVerificationResult,
};
use pdfkit_lib::PdfError;
use std::sync::atomic::{AtomicU32, Ordering};

const VALID: &[u8] = include_bytes!("fixtures/signed_valid.pdf.bin");
const TWICE: &[u8] = include_bytes!("fixtures/signed_twice.pdf.bin");
const SHA1: &[u8] = include_bytes!("fixtures/signed_sha1.pdf.bin");
const FOREIGN_CONTENT: &[u8] = include_bytes!("fixtures/signed_foreign_content.pdf.bin");
const NO_DIGEST_ATTRIBUTE: &[u8] = include_bytes!("fixtures/signed_no_digest_attribute.pdf.bin");
const MISSING_ISSUER: &[u8] = include_bytes!("fixtures/signed_missing_issuer.pdf.bin");
const TIMESTAMP: &[u8] = include_bytes!("fixtures/doc_timestamp.pdf.bin");

fn try_verify(pdf: &[u8]) -> Result<SignatureVerificationResult, PdfError> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "pdfkit_signature_{}_{}.pdf",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, pdf).unwrap();
    let result = tauri::async_runtime::block_on(verify_pdf_signatures(
        path.to_string_lossy().into_owned(),
        None,
    ));
    let _ = std::fs::remove_file(&path);
    result
}

fn verify_all(pdf: &[u8]) -> Vec<SignatureInfo> {
    let result = try_verify(pdf).unwrap();
    assert!(result.has_signatures);
    result.signatures
}

fn verify(pdf: &[u8]) -> SignatureInfo {
    let mut signatures = verify_all(pdf);
    assert_eq!(signatures.len(), 1);
    signatures.remove(0)
}

fn find(haystack: &[u8], needle: &[u8]) -> usize {
    haystack.windows(needle.len()).position(|w| w == needle).unwrap()
}

/// Replaces the first occurrence without moving any other byte.
fn patch(pdf: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = find(pdf, from.as_bytes());
    let mut out = pdf.to_vec();
    out[at..at + to.len()].copy_from_slice(to.as_bytes());
    out
}

/// Position of the hex digits of the (first) signature's /Contents.
fn contents_hex(pdf: &[u8]) -> std::ops::Range<usize> {
    let start = find(pdf, b"/Contents <") + b"/Contents <".len();
    start..start + find(&pdf[start..], b">")
}

fn with_cms(pdf: &[u8], cms: &[u8]) -> Vec<u8> {
    let range = contents_hex(pdf);
    let mut hex: String = cms.iter().map(|b| format!("{b:02X}")).collect();
    assert!(hex.len() <= range.len());
    hex.push_str(&"0".repeat(range.len() - hex.len()));
    let mut out = pdf.to_vec();
    out[range].copy_from_slice(hex.as_bytes());
    out
}

fn cms_of(pdf: &[u8]) -> Vec<u8> {
    pdf[contents_hex(pdf)]
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

/// Appends an incremental revision that adds or replaces one object.
fn append_revision(pdf: &[u8], id: u32, body: &[u8]) -> Vec<u8> {
    let marker = b"startxref\n";
    let at = pdf.windows(marker.len()).rposition(|w| w == marker).unwrap() + marker.len();
    let prev: String = pdf[at..].iter().take_while(|b| b.is_ascii_digit()).map(|&b| b as char).collect();
    let mut out = pdf.to_vec();
    let object = out.len();
    out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(b"\nendobj\n");
    let xref = out.len();
    out.extend_from_slice(
        format!(
            "xref\n{id} 1\n{object:010} 00000 n \ntrailer\n<< /Size 20 /Root 1 0 R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n"
        )
        .as_bytes(),
    );
    out
}

#[test]
fn self_signed_signature_is_valid_but_not_trusted() {
    let sig = verify(VALID);
    assert_eq!(sig.status, SignatureStatus::Valid, "{:?}", sig.status_detail);
    assert_eq!(sig.chain_status, ChainStatus::UntrustedRoot);
    assert!(sig.byte_range_valid && sig.covers_whole_document && !sig.weak_digest);
    assert_eq!(sig.field_name, "Imza1");
    assert_eq!(sig.signer_name, "PDFKit Test İmzacı (PDFKit Test)");
    assert_eq!(sig.reason.as_deref(), Some("Test"));
}

#[test]
fn one_changed_byte_is_tampering() {
    // Before the signature, after it, and inside the signature dictionary.
    for (from, to) in [("40 40 120", "41 40 120"), ("/Size 8", "/Size 9"), ("(Ankara)", "(Ankarb)")] {
        let sig = verify(&patch(VALID, from, to));
        assert_eq!(sig.status, SignatureStatus::Tampered, "{from}: {:?}", sig.status_detail);
        assert_eq!(sig.chain_status, ChainStatus::NotChecked);
    }
}

#[test]
fn zero_filled_contents_are_invalid() {
    let sig = verify(&with_cms(VALID, &[]));
    // The structure alone looks perfect, which used to be reported as intact.
    assert!(sig.byte_range_valid && sig.covers_whole_document);
    assert_eq!(sig.status, SignatureStatus::Invalid);
}

#[test]
fn wrong_signature_value_is_invalid() {
    // The RSA value is the last field of the CMS blob.
    let mut cms = cms_of(VALID);
    let last = 4 + usize::from(u16::from_be_bytes([cms[2], cms[3]])) - 1;
    cms[last] ^= 1;
    let sig = verify(&with_cms(VALID, &cms));
    assert_eq!(sig.status, SignatureStatus::Invalid, "{:?}", sig.status_detail);
}

#[test]
fn signature_of_another_document_is_rejected() {
    // Same signer, same layout, different document.
    let other = patch(VALID, "40 40 120", "10 10 120");
    assert_eq!(verify(&with_cms(&other, &cms_of(VALID))).status, SignatureStatus::Tampered);
}

#[test]
fn appended_revision_keeps_the_signature_valid_but_not_whole() {
    let sig = verify(&append_revision(VALID, 10, b"<< /Added true >>"));
    assert_eq!(sig.status, SignatureStatus::Valid, "{:?}", sig.status_detail);
    assert!(sig.byte_range_valid && !sig.covers_whole_document);
}

#[test]
fn two_signatures_are_judged_separately() {
    let sigs = verify_all(TWICE);
    assert_eq!(sigs.len(), 2);
    for sig in &sigs {
        assert_eq!(sig.status, SignatureStatus::Valid, "{}: {:?}", sig.field_name, sig.status_detail);
    }
    assert_eq!(sigs[0].signer_name, "PDFKit Test İmzacı (PDFKit Test)");
    assert!(!sigs[0].covers_whole_document && !sigs[0].is_pades);
    assert_eq!(sigs[1].signer_name, "PDFKit Test İkinci İmzacı (PDFKit Test)");
    assert!(sigs[1].covers_whole_document && sigs[1].is_pades);

    // A change in the first revision breaks both.
    for sig in verify_all(&patch(TWICE, "40 40 120", "41 40 120")) {
        assert_eq!(sig.status, SignatureStatus::Tampered, "{:?}", sig.status_detail);
    }
}

#[test]
fn legacy_sha1_signature_compares_the_encapsulated_digest() {
    let sig = verify(SHA1);
    assert_eq!(sig.status, SignatureStatus::Valid, "{:?}", sig.status_detail);
    assert!(sig.weak_digest);
    assert_eq!(verify(&patch(SHA1, "40 40 120", "41 40 120")).status, SignatureStatus::Tampered);
}

#[test]
fn document_timestamp_is_verified() {
    let sig = verify(TIMESTAMP);
    assert_eq!(sig.status, SignatureStatus::Valid, "{:?}", sig.status_detail);
    assert_eq!(sig.chain_status, ChainStatus::UntrustedRoot);
    assert_eq!(sig.signing_time.as_deref(), Some("02.01.2026 03:04 (UTC)"));
    let changed = verify(&patch(TIMESTAMP, "40 40 120", "41 40 120"));
    assert_eq!(changed.status, SignatureStatus::Tampered, "{:?}", changed.status_detail);
}

#[test]
fn cms_that_does_not_sign_the_document_is_invalid() {
    for pdf in [FOREIGN_CONTENT, NO_DIGEST_ATTRIBUTE] {
        let sig = verify(pdf);
        assert_eq!(sig.status, SignatureStatus::Invalid, "{:?}", sig.status_detail);
    }
}

#[test]
fn unsupported_format_is_never_valid() {
    let sig = verify(&patch(VALID, "/adbe.pkcs7.detached", "/adbe.x509.rsa_sha1 "));
    assert_eq!(sig.status, SignatureStatus::Unverifiable);
    assert_eq!(sig.sub_filter, "adbe.x509.rsa_sha1");
}

#[test]
fn unsigned_content_next_to_the_signature_is_rejected() {
    let end = contents_hex(VALID).end;
    let mut pdf = VALID.to_vec();
    pdf[end - 6..=end].copy_from_slice(b"> /X 1 ");
    let sig = verify(&pdf);
    assert_eq!(sig.status, SignatureStatus::Invalid);
    assert!(!sig.byte_range_valid && !sig.covers_whole_document);
}

#[test]
fn old_signature_reused_by_a_later_revision_is_rejected() {
    let start = find(VALID, b"7 0 obj\n") + b"7 0 obj\n".len();
    let end = start + find(&VALID[start..], b"\nendobj");
    let forged = patch(&VALID[start..end], "/Reason (Test)", "/Reason (Fake)");
    let sig = verify(&append_revision(VALID, 7, &forged));
    assert_eq!(sig.status, SignatureStatus::Invalid);
}

#[test]
fn indefinite_length_cms_is_supported() {
    // SEQUENCE { OID, [0] { SignedData } } with both wrappers made indefinite.
    let der = cms_of(VALID);
    assert_eq!((&der[..2], &der[4..6], &der[15..17]), (&[0x30, 0x82][..], &[0x06, 0x09][..], &[0xA0, 0x82][..]));
    let signed_data_len = 4 + usize::from(u16::from_be_bytes([der[21], der[22]]));
    let mut ber = vec![0x30, 0x80];
    ber.extend_from_slice(&der[4..15]);
    ber.extend_from_slice(&[0xA0, 0x80]);
    ber.extend_from_slice(&der[19..19 + signed_data_len]);
    ber.extend_from_slice(&[0; 4]);
    let sig = verify(&with_cms(VALID, &ber));
    assert_eq!(sig.status, SignatureStatus::Valid, "{:?}", sig.status_detail);
    assert_eq!(sig.signer_name, "PDFKit Test İmzacı (PDFKit Test)");
}

/// The certificate names an issuer download, a CRL and an OCSP responder on
/// this port. Verification must not contact any of them.
#[test]
fn verification_never_goes_online() {
    let trap = std::net::TcpListener::bind("127.0.0.1:47813").expect("trap port is in use");
    trap.set_nonblocking(true).unwrap();
    let sig = verify(MISSING_ISSUER);
    assert_eq!(sig.status, SignatureStatus::Valid, "{:?}", sig.status_detail);
    assert_eq!(sig.chain_status, ChainStatus::IncompleteChain);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(trap.accept().is_err(), "a certificate URL was contacted");
}

#[test]
fn damaged_files_never_panic() {
    // A panic inside the command would surface as TaskJoin.
    let check = |pdf: &[u8]| {
        if let Err(e) = try_verify(pdf) {
            assert!(!matches!(e, PdfError::TaskJoin(_)), "{e}");
        }
    };
    check(b"");
    check(b"not a pdf");
    for len in (0..VALID.len()).step_by(97) {
        check(&VALID[..len]);
    }
    let cms = cms_of(VALID);
    for at in (0..1500).step_by(17) {
        let mut broken = cms.clone();
        broken[at] ^= 0xFF;
        check(&with_cms(VALID, &broken));
        check(&with_cms(VALID, &cms[..at]));
    }
    for range in [
        "[0 9999999999 9999999999 9999999999]",
        "[0 0000000001 0000000002 9999999999]",
        "[0 -000000005 0000006628 0000000326]",
        "[0 0000006628 0000000626 0000000326]",
        "[1 0000000626 0000006628 0000000326]",
        "[0 0000000626 0000006628           ]",
    ] {
        let sig = verify(&patch(VALID, "[0 0000000626 0000006628 0000000326]", range));
        assert_eq!(sig.status, SignatureStatus::Invalid, "{range}");
        assert!(!sig.byte_range_valid && !sig.covers_whole_document, "{range}");
    }
}
