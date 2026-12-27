import type { Translation } from "../index";

export const compare: Record<string, Translation> = {
  "Görsel##layer": "Visual",
  // Toolbar and settings
  "PDF Karşılaştır": "Compare PDFs",
  "Metin, görsel ve belge yapısı farklarını 3 ayrık katmanda %100 çevrimdışı analiz edin":
    "Analyze text, visual and structural differences in 3 separate layers, 100% offline",
  "Sıfırla": "Reset",
  "Seçilen dosyaları ve karşılaştırma ekranını ilk haline sıfırla": "Clear the selected files and reset the comparison screen",
  "Karşılaştırma Modu": "Comparison mode",
  "Otomatik (Metin + Görsel + Yapı)": "Automatic (text + visual + structure)",
  "Yalnızca Metin Farkları": "Text differences only",
  "Görsel Karşılaştırma": "Visual comparison",
  "İçerik ve Biçim Karşılaştırması": "Content and formatting comparison",
  "Ayarlar": "Settings",
  "Yer Değiştir": "Swap",
  "Referans ve Karşılaştırılan PDF'lerin yerini değiştir": "Swap the reference and compared PDFs",
  "İptal ({percent}%)": "Cancel ({percent}%)",
  "Karşılaştır": "Compare",
  "Metin Normalizasyonu": "Text normalization",
  "Büyük/küçük harf farklarını yoksay (Türkçe İ/i, I/ı uyumlu)": "Ignore upper/lower case (supports Turkish İ/i, I/ı)",
  "Çoklu boşluk ve satır sonu farklarını yoksay": "Ignore repeated spaces and line break differences",
  "Satır sonu tire bölünmelerini birleştir": "Join words hyphenated at line ends",
  "Unicode, Ligatür & Görsel Eşik": "Unicode, ligatures & visual threshold",
  "Unicode NFC normalizasyonu (Türkçe karakter korumalı)": "Unicode NFC normalization (keeps Turkish characters)",
  "Ligatürleri (ﬁ, ﬂ, ﬀ) ve OCR boşluklarını normalize et": "Normalize ligatures (ﬁ, ﬂ, ﬀ) and OCR spacing",
  "Anti-aliasing kenar gürültüsünü filtrele": "Filter anti-aliasing edge noise",
  "Piksel Toleransı: {value}": "Pixel tolerance: {value}",
  "Fark Vurgu Renkleri": "Highlight colors",
  "Silinen (Sol)": "Deleted (left)",
  "Eklenen (Sağ)": "Added (right)",
  "Değişen / Biçim": "Modified / format",
  "Görsel / Grafik": "Visual / graphic",

  // Files and viewer
  "%{percent}": "{percent}%",
  "Karşılaştırılıyor…": "Comparing…",
  "1. Referans / Eski PDF": "1. Reference / old PDF",
  "2. Karşılaştırılan / Yeni PDF": "2. Compared / new PDF",
  "Yükleniyor…": "Loading…",
  "{n} sayfa": { one: "{n} page", other: "{n} pages" },
  "Dosya seçilmedi": "No file selected",
  "Değiştir": "Change",
  "PDF Seç": "Choose PDF",
  "PDF Belgeleri": "PDF documents",
  "Senkronize Kaydırma: Açık olduğunda iki bölme eşleşen sayfaları birlikte takip eder":
    "Synced scrolling: when on, both panes follow the matching pages together",
  "Senkron Kaydırma": "Synced scroll",
  "Bağımsız Kaydırma": "Separate scroll",
  "Yakınlaştırmayı Senkronize Et (Açıldığında yakınlaştırmayı %125'te eşitler)":
    "Sync zoom (sets both sides to 125% when turned on)",
  "Senkron Zoom": "Synced zoom",
  "Yan Yana Görüntüleme ve Fark Vurgulama": "Side-by-side view with highlighted differences",
  "Yan Yana": "Side by side",
  "Saydamlık Ayarlı Üst Üste Bindirme (Overlay)": "Overlay with adjustable transparency",
  "Saydamlık Ayarlı Üst Üste Bindirme": "Overlay with adjustable transparency",
  "Fark / Isı Haritası (Difference Map)": "Difference map / heatmap",
  "Isı Haritası": "Heatmap",
  "Piksel Fark / Isı Haritası": "Pixel difference / heatmap",
  "İki Görünüm Arasında Hızlı Geçiş": "Switch quickly between the two views",
  "Geçiş": "Flip",
  "Hızlı Geçiş Modu": "Quick flip mode",
  "Sol Sayfa #{left} ↔ Sağ Sayfa #{right}": "Left page #{left} ↔ Right page #{right}",
  "Referans (%0)": "Reference (0%)",
  "Yeni (%100)": "New (100%)",
  "Şu An Gösterilen: Yeni PDF (Sayfa {page}) — Geçiş Yap": "Now showing: new PDF (page {page}) — Switch",
  "Şu An Gösterilen: Referans PDF (Sayfa {page}) — Geçiş Yap": "Now showing: reference PDF (page {page}) — Switch",
  "Önceki Sayfa": "Previous page",
  "Sonraki Sayfa": "Next page",
  "Uzaklaştır": "Zoom out",
  "Yakınlaştır": "Zoom in",
  "Genişliğe Sığdır": "Fit width",
  "Sayfaya Sığdır": "Fit page",
  "Silinen Sayfa": "Deleted page",
  "Yeni Eklenen Sayfa": "Newly added page",
  "Taşındı → Sağ #{page}": "Moved → Right #{page}",
  "Taşındı ← Sol #{page}": "Moved ← Left #{page}",
  "Eşleşen: Sağ #{page} (%{percent})": "Match: Right #{page} ({percent}%)",
  "Eşleşen: Sol #{page} (%{percent})": "Match: Left #{page} ({percent}%)",
  "Referans (Eski) PDF dosyasını seçmek için tıklayın": "Click to choose the reference (old) PDF",
  "Referans (Eski) PDF dosyasını seçin veya buraya sürükleyin": "Choose the reference (old) PDF or drag it here",
  "Karşılaştırılacak (Yeni) PDF dosyasını seçmek için tıklayın": "Click to choose the (new) PDF to compare",
  "Karşılaştırılacak (Yeni) PDF dosyasını seçin veya buraya sürükleyin": "Choose the (new) PDF to compare or drag it here",

  // Results
  "Sonuç Özeti ({count})": "Summary ({count})",
  "{format} Raporu İndir": "Save {format} report",
  "Metin Farkı": "Text",
  "Görsel & Biçim": "Visual & format",
  "Biçim:{format} Görsel:{visual}": "Format:{format} Visual:{visual}",
  "Belge Yapısı": "Structure",
  "Sayfa:{pages} Form/Not:{notes}": "Page:{pages} Form/Note:{notes}",
  "Değişiklik olan sayfalar:": "Pages with changes:",
  "Sol [{pages}]": "Left [{pages}]",
  "Sağ [{pages}]": "Right [{pages}]",
  "Tüm Farklar": "All differences",
  "Metin": "Text",
  "Biçim & Yerleşim": "Format & layout",
  "Görsel & Grafik": "Images & graphics",
  "Anotasyon": "Annotations",
  "Form Alanları": "Form fields",
  "Üst/Altbilgi": "Header/footer",
  "Arka Plan": "Background",
  "Sayfa Yapısı": "Page structure",
  "Değişikliklerde ara…": "Search changes…",
  "İlk Değişikliğe Git": "Go to first change",
  "Önceki Değişiklik": "Previous change",
  "Sonraki Değişiklik": "Next change",
  "İki PDF seçip": "Choose two PDFs and click",
  "butonuna bastığınızda tüm metin, biçim, görsel ve yapısal farklar burada listelenir.":
    "to list all text, formatting, visual and structural differences here.",
  "Bu filtrede fark bulunmadı": "No differences in this filter",
  "Seçili kriterlere göre belgeler birbiriyle uyumlu görünüyor.":
    "By the selected criteria, the documents appear to match.",
  "Yapısal": "Structural",
  "Sol S.{page}": "Left p.{page}",
  "Sağ S.{page}": "Right p.{page}",

  // Messages
  "Bu PDF parola korumalıdır. Karşılaştırma öncesinde 'Şifrele' aracından şifresini kaldırın.":
    "This PDF is password-protected. Remove its password with the 'Encrypt' tool before comparing.",
  "Seçilen PDF dosyasında geçerli sayfa bulunamadı.": "No valid pages were found in the selected PDF.",
  "PDF dosyası açılamadı: {error}": "Could not open the PDF: {error}",
  "En fazla 2 PDF karşılaştırılabilir. İlk seçilen 2 dosya (1. Eski, 2. Yeni) olarak yüklendi.":
    "Only 2 PDFs can be compared. The first 2 files you chose were loaded (1. old, 2. new).",
  "PDF Karşılaştırıldı": "PDFs compared",
  "İki PDF arasında anlamlı bir fark bulunamadı.": "No meaningful differences were found between the two PDFs.",
  "Karşılaştırma tamamlandı: {n} fark bulundu.": {
    one: "Comparison complete: {n} difference found.",
    other: "Comparison complete: {n} differences found.",
  },
  "Karşılaştırma hatası: {error}": "Comparison error: {error}",
  "Karşılaştırma iptal edildi.": "Comparison canceled.",
  "karsilastirma_raporu.{format}": "comparison_report.{format}",
  "Rapor dışa aktarıldı: {name}": "Report exported: {name}",
  "Rapor dışa aktarma hatası: {error}": "Report export error: {error}",
  "Klasöre Git": "Show in folder",

  // Fixed texts of the Rust core (commands/compare)
  "Metin ve yapı katmanları hazırlanıyor…": "Preparing the text and structure layers…",
  "Referans PDF analiz ediliyor…": "Analyzing the reference PDF…",
  "Karşılaştırılan PDF analiz ediliyor…": "Analyzing the compared PDF…",
  "Sayfalar eşleştiriliyor…": "Matching pages…",
  "Karşılaştırma tamamlandı.": "Comparison complete.",
  "Karşılaştırma işlemi kullanıcı tarafından iptal edildi.": "The comparison was canceled by the user.",
  "Üstbilgi, altbilgi ve arka plan sınıflandırmaları sayfa koordinatları ve çoklu sayfa tekrar sezgisellerine (heuristics) dayanır.":
    "Header, footer and background classification relies on heuristics: page coordinates and repetition across pages.",
  "Bazı sayfalar taranmış görüntü (metin katmansız) içeriyor; bu sayfalarda metin farkı yerine görsel karşılaştırma uygulanır.":
    "Some pages are scanned images without a text layer; these pages are compared visually instead of by text.",
  "Shading (degrade dolgu) operatörü algılandı; karmaşık vektör degradeleri görsel katmanda karşılaştırılır.":
    "Shading (gradient fill) operator detected; complex vector gradients are compared in the visual layer.",
  "Taranmış Sayfa Görsel Farkı": "Visual difference on a scanned page",
  "Arka Plan Görseli Değiştirildi": "Background image changed",
  "Sayfa Arka Plan Dolgusu Değişti": "Page background fill changed",
  "Tablo / Çizgi Izgarası Değişikliği": "Table / line grid change",
  "Üstbilgi Değişikliği": "Header change",
  "Altbilgi Değişikliği": "Footer change",
  "Üstbilgi bölgesinde metin farkı tespit edildi (koordinat ve sayfa tekrarı sezgiseli ile sınıflandırıldı).":
    "Text difference found in the header area (classified by a coordinate and page repetition heuristic).",
  "Altbilgi bölgesinde metin farkı tespit edildi (koordinat ve sayfa tekrarı sezgiseli ile sınıflandırıldı).":
    "Text difference found in the footer area (classified by a coordinate and page repetition heuristic).",
};

/** A labelled value inside an assembled text: its Turkish pattern (one group at most) and its English form. */
type Part = [pattern: string, english: (group: string) => string];

const STYLE_PARTS: Part[] = [
  ["Font: (.+?)", (g) => `Font: ${g}`],
  ["Boyut: ([\\d.]+pt → [\\d.]+pt)", (g) => `Size: ${g}`],
  ["Renk: (#\\w{6} → #\\w{6})", (g) => `Color: ${g}`],
];
const GEOMETRY_PARTS: Part[] = [
  ["Boyut: ([\\dx]+ pt → [\\dx]+ pt)", (g) => `Size: ${g}`],
  ["Döndürme: (-?\\d+° → -?\\d+°)", (g) => `Rotation: ${g}`],
  ["(CropBox) \\(Kırpma Kutusu\\) değişti", (g) => `${g} changed`],
];

/**
 * The core joins only the parts that differ, so every combination gets its own pattern, longest first.
 * `build` receives the joined pattern, its English form and the number of the next free group.
 */
function forEachCombination(
  parts: Part[],
  separator: string,
  firstGroup: number,
  build: (pattern: string, english: string, nextGroup: number) => [RegExp, string],
): [RegExp, string][] {
  const combinations = [0b111, 0b011, 0b101, 0b110, 0b001, 0b010, 0b100].map((mask) =>
    parts.filter((_, i) => mask & (1 << i)),
  );
  return combinations.map((chosen) =>
    build(
      chosen.map(([pattern]) => pattern).join(separator),
      chosen.map(([, english], i) => english(`$${firstGroup + i}`)).join(separator),
      firstGroup + chosen.length,
    ),
  );
}

// Quoted parts come from the user's documents and may contain line breaks, hence the `s` flag.
export const comparePatterns: [RegExp, string][] = [
  // Progress, warnings and errors
  [/^Sayfa çifti (\d+) \/ (\d+) karşılaştırılıyor…$/, "Comparing page pair $1 / $2…"],
  [
    /^Sol Sayfa (\d+) ile Sağ Sayfa (\d+) arasındaki eşleşme güveni düşük \(%(\d+) benzerlik\); içerik büyük ölçüde değişmiş olabilir\.$/,
    "Low confidence in matching left page $1 with right page $2 ($3% similarity); the content may have changed substantially.",
  ],
  [/^Dosya bulunamadı: (.+)$/s, "File not found: $1"],
  [/^PDF dosyası okunamadı veya bozuk \((.+?)\): (.+)$/s, "The PDF could not be read or is damaged ($1): $2"],
  [/^JSON serileştirme hatası: (.+)$/s, "JSON serialization error: $1"],
  [
    /^Desteklenmeyen rapor formatı: (.+) \(izin verilen: json, csv, html\)$/,
    "Unsupported report format: $1 (allowed: json, csv, html)",
  ],

  // Pages
  [/^Yeni Sayfa Eklendi \(Sayfa (\d+)\)$/, "Page added (page $1)"],
  [/^İkinci belgede (\d+)\. sayfa yeni olarak eklendi \((\d+x\d+) pt\)\.$/, "Page $1 was newly added in the second document ($2 pt)."],
  [/^Sayfa Taşındı \(Sayfa (\d+) → Sayfa (\d+)\)$/, "Page moved (page $1 → page $2)"],
  [
    /^Referans belgedeki (\d+)\. sayfa, yeni belgede (\d+)\. sıraya taşındı \(%(\d+) benzerlik\)\.$/,
    "Page $1 of the reference document moved to position $2 in the new document ($3% similarity).",
  ],
  [/^Sayfa Silindi \(Sayfa (\d+)\)$/, "Page deleted (page $1)"],
  [/^Referans belgedeki (\d+)\. sayfa yeni belgede bulunmuyor\.$/, "Page $1 of the reference document is not in the new document."],
  ...forEachCombination(GEOMETRY_PARTS, ", ", 1, (pattern, english) => [
    new RegExp(`^Sayfa Geometrisi Değişti \\(${pattern}\\)$`),
    `Page geometry changed (${english})`,
  ]),
  ...forEachCombination(GEOMETRY_PARTS, "; ", 3, (pattern, english) => [
    new RegExp(`^Sayfa (\\d+) / (\\d+) geometrik özelliklerinde fark tespit edildi: ${pattern}\\.$`),
    `The geometry of pages $1 / $2 differs: ${english}.`,
  ]),

  // Text
  [/^Metin Silindi: "(.*)"$/s, 'Text deleted: "$1"'],
  [/^Referans belgedeki "(.*)" ifadesi kaldırıldı\.$/s, '"$1" was removed from the reference document.'],
  [/^Metin Eklendi: "(.*)"$/s, 'Text added: "$1"'],
  [/^Yeni belgeye "(.*)" ifadesi eklendi\.$/s, '"$1" was added to the new document.'],
  [/^Metin Değiştirildi: "(.*)" → "(.*)"$/s, 'Text changed: "$1" → "$2"'],
  [/^"(.*)" ifadesi "(.*)" olarak değiştirildi\.$/s, '"$1" was changed to "$2".'],
  [/^Metin Bloğu Taşındı: "(.*)"$/s, 'Text block moved: "$1"'],
  [/^"(.*)" metin bloğunun sayfa içindeki konumu değiştirildi\.$/s, 'The position of the text block "$1" on the page changed.'],
  [/^Satır Sonu Değişikliği: "(.*)"$/s, 'Line break change: "$1"'],
  [/^"(.*)" kelimeleri arasındaki satır\/paragraf kırılımı değişti\.$/s, 'The line/paragraph break between the words "$1" changed.'],
  ...forEachCombination(STYLE_PARTS, ", ", 1, (pattern, english, next) => [
    new RegExp(`^Biçim Değişikliği \\(${pattern}\\): "(.*)"$`, "s"),
    `Formatting change (${english}): "$${next}"`,
  ]),
  ...forEachCombination(STYLE_PARTS, ", ", 2, (pattern, english, next) => [
    new RegExp(`^"(.*)" metninin biçimi değişti \\(${pattern}\\): (.*) → (.*)\\.$`, "s"),
    `The formatting of "$1" changed (${english}): $${next} → $${next + 1}.`,
  ]),

  // Images and graphics
  [/^Görsel Fark Bölgesi \((\d+x\d+) pt\)$/, "Visual difference area ($1 pt)"],
  [
    /^Sayfa (\d+) ↔ (\d+) üzerinde \((-?\d+, -?\d+)\) koordinatında piksel düzeyinde görsel fark tespit edildi\.$/,
    "Pixel-level visual difference found on page $1 ↔ $2 at coordinates ($3).",
  ],
  [/^Görsel Konumu\/Boyutu Değişti \((.*)\)$/s, "Image position/size changed ($1)"],
  [
    /^Görsel \((\d+x\d+) px\) sayfa üzerinde \((-?\d+,-?\d+)\) konumundan \((-?\d+,-?\d+)\) konumuna taşındı veya yeniden boyutlandırıldı\.$/,
    "The image ($1 px) was moved on the page from ($2) to ($3) or resized.",
  ],
  [/^Görsel İçeriği Değiştirildi \((.*)\)$/s, "Image content changed ($1)"],
  [/^Aynı bölgedeki görsel içeriği değişti \((\d+x\d+) px → (\d+x\d+) px\)\.$/, "The image content in the same area changed ($1 px → $2 px)."],
  [/^Görsel Silindi \((.*)\)$/s, "Image deleted ($1)"],
  [/^Referans belgedeki (\d+x\d+) px boyutlu görsel kaldırıldı\.$/, "An image of $1 px was removed from the reference document."],
  [/^Yeni Görsel Eklendi \((.*)\)$/s, "Image added ($1)"],
  [/^Yeni belgeye (\d+x\d+) px boyutlu görsel eklendi\.$/, "An image of $1 px was added to the new document."],
  [/^Sayfa arka plan vektör dolgusu değişti \(Yok → (.+)\)\.$/, "The page background vector fill changed (none → $1)."],
  [/^Sayfa arka plan vektör dolgusu değişti \((.+) → Yok\)\.$/, "The page background vector fill changed ($1 → none)."],
  [/^Sayfa arka plan vektör dolgusu değişti \((.+) → (.+)\)\.$/, "The page background vector fill changed ($1 → $2)."],
  [/^Vektörel Çizim \/ Şekil Değişikliği \((\d+) → (\d+) öğe\)$/, "Vector drawing / shape change (elements: $1 → $2)"],
  [
    /^Sayfadaki vektörel şekil, çizgi veya renk özelliklerinde değişiklik tespit edildi \(Eski: (\d+) şekil, Yeni: (\d+) şekil\)\.$/,
    "Changes found in the vector shapes, lines or colors on the page (shapes before: $1, after: $2).",
  ],

  // Annotations and form fields
  [/^Anotasyon Değiştirildi \((.*)\)$/s, "Annotation changed ($1)"],
  [/^(\S+) anotasyonunun içeriği veya görünümü değiştirildi\.$/, "The content or appearance of the $1 annotation changed."],
  [/^Anotasyon Silindi \((.*)\)$/s, "Annotation deleted ($1)"],
  [/^Referans belgedeki (\S+) anotasyonu \(boş\) kaldırıldı\.$/, "The $1 annotation (empty) was removed from the reference document."],
  [/^Referans belgedeki (\S+) anotasyonu \((.*)\) kaldırıldı\.$/s, "The $1 annotation ($2) was removed from the reference document."],
  [/^Yeni Anotasyon Eklendi \((.*)\)$/s, "Annotation added ($1)"],
  [/^Yeni belgeye (\S+) anotasyonu \(boş\) eklendi\.$/, "A $1 annotation (empty) was added to the new document."],
  [/^Yeni belgeye (\S+) anotasyonu \((.*)\) eklendi\.$/s, "A $1 annotation ($2) was added to the new document."],
  [/^Form Alanı Değişti: "(.*)"$/s, 'Form field changed: "$1"'],
  [/^"(.*)" \((\w+)\) form alanının değeri değişti: "(.*)" → "(.*)"\.$/s, 'The value of the form field "$1" ($2) changed: "$3" → "$4".'],
  [/^Form Alanı Silindi: "(.*)"$/s, 'Form field deleted: "$1"'],
  [/^Referans belgedeki "(.*)" \((\w+)\) form alanı kaldırıldı\.$/s, 'The form field "$1" ($2) was removed from the reference document.'],
  [/^Yeni Form Alanı Eklendi: "(.*)"$/s, 'Form field added: "$1"'],
  [/^Yeni belgeye "(.*)" \((\w+)\) form alanı eklendi \(Değer: "(.*)"\)\.$/s, 'The form field "$1" ($2) was added to the new document (value: "$3").'],
];
