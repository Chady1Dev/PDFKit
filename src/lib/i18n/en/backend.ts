import type { Translation } from "../index";

/** Errors of the conversion engine. They arrive alone or behind a "... dönüştürme hatası: " prefix. */
const engineErrors: Record<string, string> = {
  "Dönüştürme modülü scripti bulunamadı": "The conversion module script was not found",
  "Gelişmiş motor başlatılamadı. Word ve PowerPoint dönüşümleri için sisteminizde Python 3.10+ ve gerekli kütüphanelerin (pymupdf, pdf2docx, python-docx, python-pptx, xlsxwriter) kurulu olduğundan emin olun.":
    "The advanced engine could not be started. For Word and PowerPoint conversions, make sure Python 3.10+ and the required libraries (pymupdf, pdf2docx, python-docx, python-pptx, xlsxwriter) are installed.",
  "Girdi PDF yolu belirtilmedi.": "No input PDF path was given.",
  "Çıktı dosya yolu belirtilmedi.": "No output file path was given.",
  "Hedef dosya başka bir programda açık (!)": "The target file is open in another program (!)",
};

/** [Turkish before the variable part, English before it] */
const engineErrorPrefixes: [string, string][] = [
  ["Dönüşüm modülü yüklenemedi: ", "The conversion module could not be loaded: "],
  ["Girdi PDF bulunamadı: ", "Input PDF not found: "],
  ["Girdi yolu bir dosya değil: ", "The input path is not a file: "],
  ["Geçersiz PDF dosyası başlığı: ", "Invalid PDF file header: "],
  ["Dosya başka bir programda açık veya erişim engellendi: ", "The file is open in another program or access was denied: "],
  ["Girdi dosyası okunamıyor: ", "The input file cannot be read: "],
  ["Çıktı klasörü oluşturulamadı: ", "The output folder could not be created: "],
  ["Hedef dosyaya yazılamıyor: ", "The target file cannot be written: "],
  ["PDF sayfası okunamadı: ", "The PDF page could not be read: "],
  ["Desteklenmeyen dosya formatı: ", "Unsupported file format: "],
];

export const backend: Record<string, Translation> = {
  ...engineErrors,
  "Belge parola korumalı.": "The document is password-protected.",
  "Parola yanlış.": "Wrong password.",
  "Bu belgenin eski tür şifrelemesi bu parolayla çözülemiyor. Açılış parolasını deneyin; parolada Türkçe harf varsa şifreyi başka bir programla kaldırın.":
    "The older encryption of this document cannot be opened with this password. Try the open password; if it contains non-English letters, remove the encryption with another program.",
  "AES-128 parolasında Türkçe harf kullanılamaz. AES-256 seçin veya parolayı değiştirin.":
    "An AES-128 password can only contain English letters. Choose AES-256 or change the password.",
  "Dosya bozuk veya geçerli bir PDF değil.": "The file is damaged or not a valid PDF.",
  "Metin için kullanılacak yazı tipi bulunamadı.": "No font for the text was found.",
  "Yazılacak geçerli sayfa yok.": "There are no valid pages to write.",

  // Files and data transfer
  "Dosya başka bir programda açık (!)": "The file is open in another program (!)",
  "Dosya başka bir programda açık (!). Lütfen dosyayı diğer programda kapatın veya 'Farklı Kaydet' ile kaydedin.":
    "The file is open in another program (!). Close it there or use 'Save as'.",
  "Dosya salt okunur olduğu için üzerine yazılamadı. Lütfen farklı bir adla kaydedin.":
    "The file is read-only and could not be overwritten. Please save it under a different name.",
  "Bu klasöre yazma izniniz yok. Lütfen başka bir klasör seçin.":
    "You do not have permission to write to this folder. Please choose another folder.",
  "Klasör bulunamadı. Sürücü çıkarılmış olabilir. Lütfen başka bir klasör seçin.":
    "Folder not found. The drive may have been removed. Please choose another folder.",
  "Dosya boyutu güvenlik sınırını (512 MB) aşıyor.": "The file exceeds the 512 MB safety limit.",
  "Veri aktarım için çok büyük (4 GB sınırı).": "The data is too large to transfer (4 GB limit).",
  "Geçersiz veya boş dosya yolu.": "Invalid or empty file path.",
  "Güvenlik kısıtlaması: Geçersiz dosya yolu (ADS).": "Security restriction: invalid file path (ADS).",
  "Güvenlik kısıtlaması: Rezerve edilmiş sistem dosya adı kullanılamaz.":
    "Security restriction: reserved system file names cannot be used.",
  "Güvenlik kısıtlaması: Yalnızca doğrulanmış resmi bağlantılar açılabilir.":
    "Security restriction: only verified official links can be opened.",
  "Girdi PDF dosyası veya verisi belirtilmedi": "No input PDF file or data was given",
  "Sayfa kaynakları güncellenemedi.": "The page resources could not be updated.",
  "Sansürlenen içerik dosyadan tamamen silinemedi; dosya kaydedilmedi.":
    "The redacted content could not be removed completely; the file was not saved.",

  // Conversion and Python setup
  "Dönüştürme işlemi iptal edildi.": "The conversion was cancelled.",
  "Python başarıyla indirildi ve kuruldu!": "Python was downloaded and installed.",
  "Python sistemde hazır!": "Python is ready on this system.",
  "Otomatik Python kurulumu başlatılamadı. Lütfen 'python.org'dan İndir' butonunu kullanarak kurun.":
    "The automatic Python installation could not be started. Please install it with the 'Download from python.org' button.",
  "Dönüştürme kütüphaneleri başarıyla kuruldu!": "The conversion libraries were installed.",
  "Otomatik paket kurulumu tamamlanamadı. Lütfen internet bağlantınızı kontrol edin.":
    "The automatic package installation could not be completed. Please check your internet connection.",

  // Text recognition
  "OCR için gönderilen sayfa görüntüsü geçersiz.": "The page image sent for text recognition is invalid.",
  "Geçersiz OCR dil kodu.": "Invalid OCR language code.",
  "Metin tanıma yalnızca Windows'ta kullanılabilir.": "Text recognition is only available on Windows.",
  "Metin tanıma oturumu kapanmış.": "The text recognition session has been closed.",
  "Geçersiz metin tanıma isteği.": "Invalid text recognition request.",

  // Printing
  "Varsayılan Sistem Yazıcısı": "Default system printer",
  "Yazıcı sürücüsü sayfa görüntüsünü kabul etmedi.": "The printer driver did not accept the page image.",
  "Yazdırma işi (StartDoc) başlatılamadı.": "The print job could not be started (StartDoc).",
  "Yazıcı yeni sayfayı başlatamadı.": "The printer could not start a new page.",
  "Sayfa yazdırma kuyruğuna iletilemedi.": "The page could not be sent to the print queue.",
  "Yazdırma işi tamamlanamadı.": "The print job could not be completed.",
  "Yazdırma oturumu artık açık değil.": "The print session is no longer open.",

  // Metadata labels
  "Başlık": "Title",
  "Yazar": "Author",
  "Konu": "Subject",
  "Anahtar Kelimeler": "Keywords",
  "Oluşturan Uygulama": "Creator application",
  "PDF Üreticisi": "PDF producer",
  "Oluşturma Tarihi": "Creation date",
  "Son Değiştirme Tarihi": "Last modified",

  // Signatures
  "Bilinmiyor": "Unknown",
  "Bilinmeyen İmza Sahibi": "Unknown signer",
  "Sertifika Sağlayıcısı Okunamadı": "Certificate issuer could not be read",
  "İmzanın kapsadığı bayt aralığı (ByteRange) eksik veya hatalı.":
    "The byte range covered by the signature (ByteRange) is missing or malformed.",
  "Dosya, imzanın kapsadığı bölümden daha kısa; bir kısmı eksik.":
    "The file is shorter than the part covered by the signature; some of it is missing.",
  "İmza sözlüğü, imzanın kapsadığı bölümün dışında.":
    "The signature dictionary lies outside the part covered by the signature.",
  "İmzasız bırakılan bölümde imza verisinden başka içerik var.":
    "The part left unsigned contains something other than the signature data.",
  "Belgenin içeriği, imzalanan içerikle eşleşmiyor.":
    "The content of the document does not match the content that was signed.",
  "İmza değeri, imzalayanın sertifikasıyla eşleşmiyor.":
    "The signature value does not match the signer's certificate.",
  "İmza, belgenin içeriğine bağlanmamış (belge özeti eksik).":
    "The signature is not bound to the content of the document (the document digest is missing).",
  "İmza verisinin yapısı hatalı.": "The signature data is malformed.",
  "İmzalayanın sertifikası belgeye eklenmemiş.": "The signer's certificate is not included in the document.",
  "İmzada Windows'un desteklemediği bir algoritma kullanılmış.":
    "The signature uses an algorithm that Windows does not support.",
  "İmza verisi bozuk.": "The signature data is corrupted.",
  "İmza verisi boş veya bozuk.": "The signature data is empty or corrupted.",
  "İmza, bu belge yerine başka bir içeriği imzalıyor.":
    "The signature signs some other content instead of this document.",
  "İmza verisinde geçerli bir imzalayan yok.": "The signature data contains no valid signer.",
  "Tek imzada beklenenden çok fazla imzalayan var.": "A single signature contains far more signers than expected.",
};

const escape = (text: string) => text.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&");
/** A fixed beginning followed by a part that stays as it is. */
const prefix = (turkish: string, english: string): [RegExp, string] => [
  new RegExp(`^${escape(turkish)}(.+)$`, "s"),
  `${english}$1`,
];

/** A fixed beginning followed by one of several known texts. */
const wrapped = (turkish: string, english: string, details: Record<string, string>) =>
  Object.entries(details).map(([key, text]): [RegExp, string] => [
    new RegExp(`^${escape(turkish + key)}$`),
    english + text,
  ]);

const wrappedEngineErrors = [
  ["Word dönüştürme hatası: ", "Word conversion failed: "],
  ["PowerPoint dönüştürme hatası: ", "PowerPoint conversion failed: "],
].flatMap(([turkish, english]): [RegExp, string][] => [
  ...wrapped(turkish, english, engineErrors),
  ...engineErrorPrefixes.map(([key, text]) => prefix(turkish + key, english + text)),
  prefix(turkish, english),
]);

/** Windows words the reason in its own language, so the usual ones are recognised by their number. */
const ioErrors = (
  [
    [2, "the file was not found"],
    [3, "the folder was not found"],
    [19, "the disk is write-protected"],
    [21, "the drive is not ready"],
    [112, "there is not enough space on the disk"],
    [123, "the file name is not valid"],
  ] as const
).map(([code, reason]): [RegExp, string] => [
  new RegExp(`^Dosya okuma/yazma hatası: .*\\(os error ${code}\\)$`, "s"),
  `File read/write error: ${reason} (os error ${code})`,
]);

export const backendPatterns: [RegExp, string][] = [
  ...wrappedEngineErrors,
  ...engineErrorPrefixes.map(([turkish, english]) => prefix(turkish, english)),

  ...ioErrors,
  prefix("Dosya okuma/yazma hatası: ", "File read/write error: "),
  prefix("PDF işlenemedi: ", "The PDF could not be processed: "),
  prefix("Office dosyası oluşturulamadı: ", "The Office file could not be created: "),
  prefix("PowerPoint şablonu okunamadı: ", "The PowerPoint template could not be read: "),
  ...wrapped("Görsel açılamadı: ", "The image could not be opened: ", {
    "dosyada görüntü yok": "the file contains no picture",
  }),
  prefix("Görsel açılamadı: ", "The image could not be opened: "),
  prefix("İşlem beklenmedik şekilde durdu: ", "The operation stopped unexpectedly: "),
  [
    /^Geçersiz sayfa aralığı: (\d+)-(\d+) \(belgenin sayfa sayısı: (\d+)\)\.$/,
    "Invalid page range: $1-$2 (pages in the document: $3).",
  ],
  [/^Geçersiz döndürme açısı: (-?\d+)\.$/, "Invalid rotation angle: $1."],
  [/^Belgede (\d+)\. sayfa yok \(sayfa sayısı: (\d+)\)\.$/, "The document has no page $1 (number of pages: $2)."],
  [/^En az (\d+) dosya gerekli\.$/, "At least $1 files are required."],
  [
    /^Güvenlik kısıtlaması: Yalnızca (\..+) uzantılı dosyalara yazma izni vardır\.$/,
    "Security restriction: only files with these extensions can be written: $1",
  ],
  [
    /^Sayfa (\d+) için sansür görüntüsü oluşturulamadı; dosya kaydedilmedi\.$/,
    "The redaction image for page $1 could not be created; the file was not saved.",
  ],

  ...wrapped("Geçersiz ikili veri paketi: ", "Invalid binary data packet: ", {
    "bayt dizisi bekleniyordu": "an array of bytes was expected",
    "ikili gövde bekleniyordu": "a binary body was expected",
    "fazladan veri bölümü": "there is an extra data section",
    "uzunluk alanı eksik": "the length field is missing",
    "bölüm uzunluğu veriyi aşıyor": "the section is longer than the data",
  }),
  [/^Geçersiz ikili veri paketi: (\d+)\. veri bölümü eksik$/, "Invalid binary data packet: data section $1 is missing"],
  prefix("Geçersiz ikili veri paketi: ", "Invalid binary data packet: "),

  [/^(\d+)\. sayfada zaten seçilebilir metin var\.$/, "Page $1 already contains selectable text."],
  prefix("Windows metin tanıma motoru hata verdi: ", "The Windows text recognition engine reported an error: "),
  [
    /^"(.+)" dili için metin tanıma bileşeni bu bilgisayarda yüklü değil\.$/,
    'The text recognition component for the language "$1" is not installed on this computer.',
  ],

  prefix("Yazıcı açılamadı: ", "The printer could not be opened: "),
  prefix("Yazıcı aygıt içeriği (DC) oluşturulamadı: ", "The printer device context (DC) could not be created: "),
  prefix("Baskı sayfası ayrıştırılamadı: ", "The print page could not be parsed: "),
  ...wrapped("Windows PDF işleyicisi hatası: ", "Windows PDF renderer error: ", {
    "beklenmeyen görüntü biçimi": "unexpected image format",
  }),
  prefix("Windows PDF işleyicisi hatası: ", "Windows PDF renderer error: "),
  [/^Sayfa (\d+) işlenemedi: beklenmeyen görüntü biçimi$/, "Page $1 could not be processed: unexpected image format"],
  [/^Sayfa (\d+) işlenemedi: (.+)$/s, "Page $1 could not be processed: $2"],

  [/^İmza Alanı \((\d+:\d+)\)$/, "Signature field ($1)"],
  [/^Sayısal İmza #(\d+)$/, "Digital signature #$1"],
  [/^Windows bu imzayı denetleyemedi \(hata (0x[0-9A-F]+)\)\.$/, "Windows could not check this signature (error $1)."],
  [/^Bu imza biçimi desteklenmiyor \(Bilinmiyor\)\.$/, "This signature format is not supported (unknown)."],
  [/^Bu imza biçimi desteklenmiyor \((.+)\)\.$/, "This signature format is not supported ($1)."],

  // Activity log entries with a variable part, stored in Turkish.
  [/^Metin Belgesi Dönüşümü Yapıldı$/, "Converted to text document"],
  [/^(.+) Dönüşümü Yapıldı$/, "Converted to $1"],
  [/^1 fark tespit edildi$/, "1 difference found"],
  [/^(\d+) fark tespit edildi$/, "$1 differences found"],
];
