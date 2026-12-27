#requires -Version 7.2
using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates
using namespace System.Security.Cryptography.Pkcs
using namespace System.Formats.Asn1
# Regenerates the signed PDF fixtures used by tests/signature_tests.rs.
#
#   pwsh -NoProfile -File generate_signature_fixtures.ps1
#
# Every key pair is created in memory and thrown away when the script ends: no
# private key is written to disk and no Windows certificate store is touched.
# The files end in .pdf.bin because *.pdf is git-ignored.
param([string]$OutDir = $PSScriptRoot)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security.Cryptography.Pkcs

$Latin1 = [Text.Encoding]::Latin1
$NotBefore = [DateTimeOffset]::new(2020, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
$NotAfter = [DateTimeOffset]::new(2119, 1, 1, 0, 0, 0, [TimeSpan]::Zero)
$Sha1 = '1.3.14.3.2.26'
$Sha256 = '2.16.840.1.101.3.4.2.1'
# Nothing may ever connect here; the test suite listens on this port to prove it.
$TrapUrl = 'http://127.0.0.1:47813'

# --- Certificates -----------------------------------------------------------

function New-RsaRequest([string]$Subject) {
    [CertificateRequest]::new($Subject, [RSA]::Create(2048), [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
}

function New-SelfSigned([string]$Subject) {
    (New-RsaRequest $Subject).CreateSelfSigned($NotBefore, $NotAfter)
}

# --- PDF skeleton -----------------------------------------------------------

$ByteRangePlaceholder = '/ByteRange [0 0000000000 0000000000 0000000000]'
$ContentsHexLength = 6000

function New-SignatureDict([string]$Type, [string]$SubFilter, [string]$Extra) {
    "<< /Type /$Type /Filter /Adobe.PPKLite /SubFilter /$SubFilter $ByteRangePlaceholder " +
    "/Contents <$('0' * $ContentsHexLength)> $Extra>>"
}

# Appends numbered objects plus a classic xref section to $Text.
function Add-Revision([string]$Text, [Collections.IDictionary]$Objects, [int]$Size, [int]$Prev) {
    # Enumerate entries: indexing an ordered dictionary with an int is positional.
    $offsets = [ordered]@{}
    foreach ($entry in $Objects.GetEnumerator()) {
        $offsets["$($entry.Key)"] = $Text.Length
        $Text += "$($entry.Key) 0 obj`n$($entry.Value)`nendobj`n"
    }
    $xref = $Text.Length
    $Text += "xref`n"
    if ($Prev -eq 0) { $Text += "0 1`n0000000000 65535 f `n" }
    foreach ($id in $offsets.Keys) {
        $Text += "$id 1`n{0:D10} 00000 n `n" -f $offsets[$id]
    }
    $prevEntry = if ($Prev) { " /Prev $Prev" } else { '' }
    $Text + "trailer`n<< /Size $Size /Root 1 0 R$prevEntry >>`nstartxref`n$xref`n%%EOF`n"
}

function New-UnsignedPdf([string]$SignatureDict) {
    $content = '0.2 0.4 0.8 rg 40 40 120 60 re f'
    Add-Revision "%PDF-1.7`n%test fixture`n" ([ordered]@{
            1 = '<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>'
            2 = '<< /Type /Pages /Kids [3 0 R] /Count 1 >>'
            3 = '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 5 0 R /Annots [6 0 R] >>'
            4 = '<< /Fields [6 0 R] /SigFlags 3 >>'
            5 = "<< /Length $($content.Length) >>`nstream`n$content`nendstream"
            6 = '<< /Type /Annot /Subtype /Widget /FT /Sig /T (Imza1) /V 7 0 R /P 3 0 R /Rect [0 0 0 0] /F 132 >>'
            7 = $SignatureDict
        }) 8 0
}

# Fills the last ByteRange/Contents placeholder pair. $Signer receives the bytes
# covered by the signature and returns the CMS blob.
function Complete-Signature([string]$Text, [scriptblock]$Signer) {
    $range = $Text.LastIndexOf($ByteRangePlaceholder)
    $gapStart = $Text.IndexOf('/Contents <', $range) + '/Contents '.Length
    $gapEnd = $Text.IndexOf('>', $gapStart) + 1
    $filled = '/ByteRange [0 {0:D10} {1:D10} {2:D10}]' -f $gapStart, $gapEnd, ($Text.Length - $gapEnd)
    $Text = $Text.Remove($range, $filled.Length).Insert($range, $filled)

    [byte[]]$covered = $Latin1.GetBytes($Text.Substring(0, $gapStart) + $Text.Substring($gapEnd))
    [byte[]]$cms = & $Signer $covered
    $hex = [Convert]::ToHexString($cms)
    if ($hex.Length -gt $ContentsHexLength) { throw "CMS too large: $($hex.Length)" }
    $Text.Remove($gapStart + 1, $hex.Length).Insert($gapStart + 1, $hex)
}

function Save-Fixture([string]$Name, [string]$Text) {
    [IO.File]::WriteAllBytes((Join-Path $OutDir "$Name.pdf.bin"), $Latin1.GetBytes($Text))
    Write-Host "$Name.pdf.bin  $($Text.Length) bytes"
}

# --- CMS helpers ------------------------------------------------------------

# signing-certificate-v2, the signed attribute PAdES and RFC 3161 require.
function New-SigningCertificateAttribute($Cert) {
    $w = [AsnWriter]::new([AsnEncodingRules]::DER)
    [void]$w.PushSequence(); [void]$w.PushSequence(); [void]$w.PushSequence()
    $w.WriteOctetString([SHA256]::HashData($Cert.RawData))
    $w.PopSequence(); $w.PopSequence(); $w.PopSequence()
    [AsnEncodedData]::new([Oid]::new('1.2.840.113549.1.9.16.2.47'), $w.Encode())
}

# .NET adds contentType and messageDigest as soon as one attribute is present.
# With -Bare there are no signed attributes: the document digest is signed directly.
function New-Cms([byte[]]$Content, [bool]$Detached, $Cert, [string]$DigestOid = $Sha256,
    [string]$ContentType = '1.2.840.113549.1.7.1', [switch]$Bare) {
    $cms = [SignedCms]::new([ContentInfo]::new([Oid]::new($ContentType), $Content), $Detached)
    $signer = [CmsSigner]::new($Cert)
    $signer.DigestAlgorithm = [Oid]::new($DigestOid)
    $signer.IncludeOption = [X509IncludeOption]::EndCertOnly
    if (-not $Bare) { [void]$signer.SignedAttributes.Add((New-SigningCertificateAttribute $Cert)) }
    $cms.ComputeSignature($signer, $true)
    , $cms.Encode()
}

# A SignerInfo whose signed attributes do NOT contain messageDigest: the RSA
# signature is genuine but nothing ties it to the document.
function New-CmsWithoutMessageDigest($Cert) {
    $context0 = [Asn1Tag]::new([TagClass]::ContextSpecific, 0, $true)
    $attrs = [AsnWriter]::new([AsnEncodingRules]::DER)
    [void]$attrs.PushSetOf()
    [void]$attrs.PushSequence()
    $attrs.WriteObjectIdentifier('1.2.840.113549.1.9.3') # contentType
    [void]$attrs.PushSetOf()
    $attrs.WriteObjectIdentifier('1.2.840.113549.1.7.1')
    $attrs.PopSetOf()
    $attrs.PopSequence()
    $attrs.PopSetOf()
    [byte[]]$attrBytes = $attrs.Encode()
    $rsa = [RSACertificateExtensions]::GetRSAPrivateKey($Cert)
    [byte[]]$signature = $rsa.SignData($attrBytes, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
    # The same bytes are embedded under an IMPLICIT [0] tag.
    [byte[]]$implicitAttrs = $attrBytes.Clone()
    $implicitAttrs[0] = 0xA0

    $serial = [Numerics.BigInteger]::Parse("0$($Cert.SerialNumber)", 'HexNumber')
    $w = [AsnWriter]::new([AsnEncodingRules]::DER)
    [void]$w.PushSequence()
    $w.WriteObjectIdentifier('1.2.840.113549.1.7.2')
    [void]$w.PushSequence($context0)
    [void]$w.PushSequence()
    $w.WriteInteger(1)
    [void]$w.PushSetOf()
    [void]$w.PushSequence(); $w.WriteObjectIdentifier($Sha256); $w.WriteNull(); $w.PopSequence()
    $w.PopSetOf()
    [void]$w.PushSequence(); $w.WriteObjectIdentifier('1.2.840.113549.1.7.1'); $w.PopSequence()
    [void]$w.PushSetOf($context0); $w.WriteEncodedValue($Cert.RawData); $w.PopSetOf($context0)
    [void]$w.PushSetOf()
    [void]$w.PushSequence()
    $w.WriteInteger(1)
    [void]$w.PushSequence(); $w.WriteEncodedValue($Cert.IssuerName.RawData); $w.WriteInteger($serial); $w.PopSequence()
    [void]$w.PushSequence(); $w.WriteObjectIdentifier($Sha256); $w.WriteNull(); $w.PopSequence()
    $w.WriteEncodedValue($implicitAttrs)
    [void]$w.PushSequence(); $w.WriteObjectIdentifier('1.2.840.113549.1.1.1'); $w.WriteNull(); $w.PopSequence()
    $w.WriteOctetString($signature)
    $w.PopSequence()
    $w.PopSetOf()
    $w.PopSequence()
    $w.PopSequence($context0)
    $w.PopSequence()
    , $w.Encode()
}

# --- Fixtures ---------------------------------------------------------------

$info = "/M (D:20260102030405+03'00') /Reason (Test) /Location (Ankara) "
$self = New-SelfSigned 'CN=PDFKit Test İmzacı, O=PDFKit Test'

# Ordinary detached signature, self-signed certificate.
$valid = Complete-Signature (New-UnsignedPdf (New-SignatureDict 'Sig' 'adbe.pkcs7.detached' $info)) {
    param($data) New-Cms $data $true $self
}
Save-Fixture 'signed_valid' $valid

# A second signer, using no signed attributes, appended an incremental revision
# to the file above.
$other = New-SelfSigned 'CN=PDFKit Test İkinci İmzacı, O=PDFKit Test'
$prev = [int]([regex]::Match($valid, 'startxref\n(\d+)').Groups[1].Value)
$twice = Add-Revision $valid ([ordered]@{
        4 = '<< /Fields [6 0 R 8 0 R] /SigFlags 3 >>'
        8 = '<< /Type /Annot /Subtype /Widget /FT /Sig /T (Imza2) /V 9 0 R /P 3 0 R /Rect [0 0 0 0] /F 132 >>'
        9 = New-SignatureDict 'Sig' 'ETSI.CAdES.detached' $info
    }) 10 $prev
Save-Fixture 'signed_twice' (Complete-Signature $twice { param($data) New-Cms $data $true $other -Bare })

# Legacy adbe.pkcs7.sha1: the CMS encapsulates the SHA-1 digest of the ranges.
Save-Fixture 'signed_sha1' (Complete-Signature (New-UnsignedPdf (New-SignatureDict 'Sig' 'adbe.pkcs7.sha1' $info)) {
        param($data) New-Cms ([SHA1]::HashData([byte[]]$data)) $false $self $Sha1
    })

# Detached subfilter, but the CMS carries (and signs) unrelated content.
Save-Fixture 'signed_foreign_content' (Complete-Signature (New-UnsignedPdf (New-SignatureDict 'Sig' 'adbe.pkcs7.detached' $info)) {
        param($data) New-Cms ([Text.Encoding]::ASCII.GetBytes('something else entirely')) $false $self
    })

# Signed attributes without messageDigest.
Save-Fixture 'signed_no_digest_attribute' (Complete-Signature (New-UnsignedPdf (New-SignatureDict 'Sig' 'adbe.pkcs7.detached' $info)) {
        param($data) New-CmsWithoutMessageDigest $self
    })

# ECDSA leaf whose issuer is not embedded. AIA, CRL and OCSP all point at the
# trap URL, so any attempt to go online is observable.
$p256 = [ECCurve+NamedCurves]::nistP256
$caRequest = [CertificateRequest]::new(
    'CN=PDFKit Test Kök, O=PDFKit Test', [ECDsa]::Create($p256), [HashAlgorithmName]::SHA256)
$caRequest.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($true, $false, 0, $true))
$ca = $caRequest.CreateSelfSigned($NotBefore, $NotAfter)
$leafKey = [ECDsa]::Create($p256)
$leafRequest = [CertificateRequest]::new('CN=PDFKit Test Zincir, O=PDFKit Test', $leafKey, [HashAlgorithmName]::SHA256)
$leafRequest.CertificateExtensions.Add(
    [X509AuthorityInformationAccessExtension]::new([string[]]@("$TrapUrl/ocsp"), [string[]]@("$TrapUrl/ca.cer"), $false))
$leafRequest.CertificateExtensions.Add(
    [CertificateRevocationListBuilder]::BuildCrlDistributionPointExtension([string[]]@("$TrapUrl/ca.crl"), $false))
$leaf = [ECDsaCertificateExtensions]::CopyWithPrivateKey(
    $leafRequest.Create($ca, $NotBefore, $NotAfter, [byte[]](1..8)), $leafKey)
Save-Fixture 'signed_missing_issuer' (Complete-Signature (New-UnsignedPdf (New-SignatureDict 'Sig' 'ETSI.CAdES.detached' $info)) {
        param($data) New-Cms $data $true $leaf
    })

# RFC 3161 document timestamp.
$tsaRequest = New-RsaRequest 'CN=PDFKit Test Zaman Damgası, O=PDFKit Test'
$tsaUsage = [OidCollection]::new()
[void]$tsaUsage.Add([Oid]::new('1.3.6.1.5.5.7.3.8'))
$tsaRequest.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($tsaUsage, $true))
$tsa = $tsaRequest.CreateSelfSigned($NotBefore, $NotAfter)
Save-Fixture 'doc_timestamp' (Complete-Signature (New-UnsignedPdf (New-SignatureDict 'DocTimeStamp' 'ETSI.RFC3161' '')) {
        param($data)
        $token = [Rfc3161TimestampTokenInfo]::new(
            [Oid]::new('1.2.3.4.5'), [Oid]::new($Sha256),
            [ReadOnlyMemory[byte]][SHA256]::HashData([byte[]]$data), [ReadOnlyMemory[byte]][byte[]](1, 2, 3),
            [DateTimeOffset]::new(2026, 1, 2, 3, 4, 5, [TimeSpan]::Zero))
        New-Cms $token.Encode() $false $tsa $Sha256 '1.2.840.113549.1.9.16.1.4'
    })
