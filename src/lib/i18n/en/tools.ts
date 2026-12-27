import type { Translation } from "../index";

export const tools: Record<string, Translation> = {
  // Shared by several tools
  "Klasöre Git": "Show in folder",
  "Klasörde Göster": "Show in folder",
  "Hata: {error}": "Error: {error}",
  "Açılamadı: {error}": "Could not open: {error}",
  "Kaydedildi: {name} — {n} sayfa, {size}": {
    one: "Saved: {name} — {n} page, {size}",
    other: "Saved: {name} — {n} pages, {size}",
  },
  "Kaydedildi: {name} ({n} sayfa)": { one: "Saved: {name} ({n} page)", other: "Saved: {name} ({n} pages)" },
  "{n} sayfa": { one: "{n} page", other: "{n} pages" },
  "{n} sayfa · {size}": { one: "{n} page · {size}", other: "{n} pages · {size}" },
  "{n} seçili": "{n} selected",
  "{selected} / {n} sayfa seçildi": { one: "{selected} / {n} page selected", other: "{selected} / {n} pages selected" },
  "{selected} / {n} sayfa seçili": { one: "{selected} / {n} page selected", other: "{selected} / {n} pages selected" },
  "Tümünü Seç": "Select all",
  "Seçimi Kaldır": "Deselect",
  "Tüm seçimleri iptal et": "Clear the whole selection",
  "Seçimleri İptal Et ({n})": "Clear selection ({n})",
  "{angle}° Döndür": "Rotate {angle}°",
  Kaydet: "Save",
  Sil: "Delete",
  Kaldır: "Remove",
  Kapat: "Close",
  Vazgeç: "Cancel",
  Önerilen: "Recommended",

  // Merge
  "PDF Birleştir": "Merge PDFs",
  "Dosyaları ekle, tutamaçla sırala, birleştir": "Add files, drag the handles to reorder, then merge",
  "Birleştir ve Kaydet": "Merge and save",
  "PDF'leri sürükleyin veya seçin (en az 2)": "Drop PDFs here or click to choose (at least 2)",
  okunamadı: "unreadable",
  "parola korumalı": "password-protected",
  "birlesik.pdf": "merged.pdf",
  "PDF Birleştirildi": "PDFs merged",

  // Split
  "PDF Ayır": "Split PDF",
  "İstediğiniz sayfaları TİK atarak seçip tek bir PDF yapabilir veya sayfaları ayrı ayrı dosyalara bölebilirsiniz.":
    "Tick the pages you want and save them as a single PDF, or split pages into separate files.",
  "Seçilenleri Tek PDF Yap ({n})": "Save selected as one PDF ({n})",
  "Aralıklara Göre Böl ({n} dosya)": { one: "Split by range ({n} file)", other: "Split by range ({n} files)" },
  "Seçilenleri Ayrı Dosya Yap ({n} dosya)": {
    one: "Save selected separately ({n} file)",
    other: "Save selected separately ({n} files)",
  },
  "Her Sayfayı Ayrı Dosya Yap ({n} dosya)": {
    one: "Save each page separately ({n} file)",
    other: "Save each page separately ({n} files)",
  },
  "Ayırılacak PDF'i sürükleyin veya seçin": "Drop the PDF to split here or click to choose",
  "Sayfa seçimi yapılmadı (Tüm sayfalar)": "No pages selected (all pages)",
  "Özel Aralık:": "Custom range:",
  "örn. 1-3, 5-8": "e.g. 1-3, 5-8",
  "1 ile {n} arasında sayfa veya aralık yazın": "Enter pages or ranges from 1 to {n}",
  "{stem}_secilen_sayfalar.pdf": "{stem}_selected_pages.pdf",
  "{n} sayfa içeren PDF başarıyla kaydedildi: {name}": {
    one: "PDF with {n} page saved: {name}",
    other: "PDF with {n} pages saved: {name}",
  },
  "{n} adet PDF dosyası oluşturuldu: {name}": {
    one: "{n} PDF file created: {name}",
    other: "{n} PDF files created: {name}",
  },
  "Seçilen sayfalar açık belgenin üzerine kaydedilemez. Farklı bir dosya adı seçin.":
    "The selected pages cannot be saved over the open document. Choose a different file name.",
  "Sayfalar Ayrıldı (Tek PDF)": "Pages split (single PDF)",
  "Sayfalar Ayrıldı (Klasöre)": "Pages split (to folder)",

  // Rotate
  "Sayfa Döndür": "Rotate pages",
  "Döndürmek istediğiniz sayfaları seçip açıyı belirleyerek kaydedin (seçim yapmazsanız tüm belge döndürülür).":
    "Select the pages to rotate, pick an angle and save (with no selection the whole document is rotated).",
  "Döndürülecek PDF'i sürükleyin veya seçin": "Drop the PDF to rotate here or click to choose",
  "Seçim yapılmadı (Tüm sayfalar döndürülecek)": "Nothing selected (all pages will be rotated)",
  "{stem}_dondurulmus_{angle}deg.pdf": "{stem}_rotated_{angle}deg.pdf",
  "{n} sayfa {angle}° döndürülerek kaydedildi: {name}": {
    one: "{n} page rotated {angle}° and saved: {name}",
    other: "{n} pages rotated {angle}° and saved: {name}",
  },
  "Tüm sayfalar {angle}° döndürülerek kaydedildi: {name}": "All pages rotated {angle}° and saved: {name}",

  // Organize
  "Organize Et": "Organize",
  "Sayfaları döndürün, sıralayın veya silin · Onay kutusuyla çoklu seçim yapın":
    "Rotate, reorder or delete pages · Use the checkboxes to select several",
  "Düzenlenecek PDF'i sürükleyin veya seçin": "Drop the PDF to organize here or click to choose",
  "Seçilenleri Ayrı PDF Yap ({n})": "Save selected as new PDF ({n})",
  "Yalnızca seçilen sayfaları, üzerlerindeki sıra numarasına göre yeni bir PDF olarak kaydeder. Açık belge değişmez.":
    "Saves only the selected pages as a new PDF, in the order of the numbers shown on them. The open document does not change.",
  "Tüm Sayfaları Kaydet ({n})": "Save all pages ({n})",
  "Seçimden bağımsız olarak belgedeki tüm sayfaları kaydeder.":
    "Saves all pages of the document, whatever is selected.",
  "duzenlenmis.pdf": "organized.pdf",
  "Organize Edildi": "Organized",

  // Compress
  "PDF Sıkıştır": "Compress PDF",
  Sıkıştır: "Compress",
  "Gereksiz verileri temizler, seçilen seviyeye göre görselleri küçültür":
    "Removes unneeded data and, depending on the level, makes images smaller",
  "Dosyayı Değiştir": "Change file",
  "Yeni Dosya": "New file",
  "Sıkıştırılacak PDF belgesini sürükleyin veya seçin": "Drop the PDF to compress here or click to choose",
  "Mevcut Boyut:": "Current size:",
  "PDF belgesi hazırlandı": "PDF document ready",
  "Başka bir dosya seç": "Choose another file",
  "Sıkıştırma Seviyesi": "Compression level",
  "İhtiyacınıza en uygun kalite ve dosya boyutu dengesini belirleyin":
    "Choose the balance of quality and file size that suits you",
  Kayıpsız: "Lossless",
  "Meta veri temizleme ve akış optimizasyonu. Görsellerde sıfır kalite kaybı.":
    "Metadata cleanup and stream optimization. No quality loss in images.",
  Dengeli: "Balanced",
  "Ekran ve e-posta için ideal. Görseller yüksek kalitede yeniden örneklendirilir.":
    "Ideal for screen and email. Images are resampled at high quality.",
  Yüksek: "High",
  "Maksimum boyut tasarrufu. Büyük belgeler, arşiv ve web yüklemeleri için en iyisi.":
    "Maximum size savings. Best for large documents, archiving and web uploads.",
  "{stem}_sikistirilmis.pdf": "{stem}_compressed.pdf",
  "Bu belge zaten maksimum düzeyde optimize edilmiş. Orijinal dosya boyutu korundu.":
    "This document is already fully optimized. The original file size was kept.",
  "Sıkıştırma tamam: %{percent} küçülme ({before} ➔ {after})": "Compressed: {percent}% smaller ({before} ➔ {after})",
  "PDF Sıkıştırıldı": "PDF compressed",
  "Belge Zaten Optimize Edilmiş": "Document already optimized",
  "Güvenlik Koruması": "Safeguard",
  "Mevcut Dosya Boyutu": "Current file size",
  "Tüm veri akışları ve nesneler zaten azami derecede sıkıştırılmış durumda.":
    "All data streams and objects are already compressed as far as possible.",
  "Boyut Artışı Engellendi": "Size increase prevented",
  "PDF nesne tabloları sebebiyle dosyanın büyümesini engellemek için işlem güvenle sonlandırıldı. Diske daha büyük bir kopya kaydedilmedi.":
    "The operation was safely stopped because PDF object tables would have made the file larger. No larger copy was saved to disk.",
  "Sıkıştırma Tamamlandı!": "Compression complete!",
  "Dosya yapısı ve görsel netliği korunarak optimize edildi.":
    "Optimized while preserving file structure and image clarity.",
  "Önceki Boyut": "Previous size",
  "Yeni Boyut": "New size",
  "Sağlanan Kazanç": "Savings",
  "%{percent} Küçülme": "{percent}% smaller",
  "Kazanç: %{percent} ({size} tasarruf)": "Savings: {percent}% ({size} saved)",
  "Kaydedilen Konum:": "Saved to:",

  // Convert: output formats (converter view and export dialog)
  "Hedef Çıktı Formatı Seçin": "Choose an output format",
  ".docx formatı": ".docx format",
  "Gelişmiş Düzen Analizi": "Advanced layout analysis",
  "%99 Uyumlu": "99% compatible",
  ".pptx sunum slaytları": ".pptx presentation slides",
  "16:9 Sunum Slaytları": "16:9 presentation slides",
  ".xlsx hesap tablosu": ".xlsx spreadsheet",
  "Tablo & Veri Ayrıştırma": "Table & data extraction",
  "Düz Metin": "Plain text",
  ".txt metin dosyası": ".txt text file",
  "Evrensel Metin Standartı": "Universal text standard",
  "Metin Belgesi": "Text document",
  "Sayfa Görseli": "Page image",
  "Mevcut sayfayı yüksek çözünürlüklü görsel olarak kaydet": "Save the current page as a high-resolution image",
  "PNG (Kayıpsız)": "PNG (lossless)",
  "JPEG (Kompakt)": "JPEG (compact)",
  Görsel: "Image",
  "Tanınan Belge Dili (Karakter Boşluk Düzeltmesi):": "Document language (character spacing fix):",
  "Türkçe (ç, ğ, ı, ö, ş, ü otomatik koruma)": "Turkish (ç, ğ, ı, ö, ş, ü kept automatically)",
  "İngilizce - US": "English - US",
  "Almanca - DE": "German - DE",
  "Fransızca - FR": "French - FR",
  "Dönüştür ve Dışa Aktar": "Convert and export",

  // Convert: progress and results
  "Başlatılıyor...": "Starting…",
  "Dönüştürülüyor...": "Converting…",
  "Dönüştürme başlatılıyor...": "Starting conversion…",
  "Dönüştürme Tamamlandı (%100)": "Conversion complete (100%)",
  "Sayfa Çözümleniyor: Sayfa {current} / {total} (%{percent})": "Analyzing: page {current} / {total} ({percent}%)",
  "Word Sayfası Oluşturuluyor: Sayfa {current} / {total} (%{percent})":
    "Building Word document: page {current} / {total} ({percent}%)",
  "Slayt Oluşturuluyor: Sayfa {current} / {total} (%{percent})": "Building slides: page {current} / {total} ({percent}%)",
  "İşleniyor: Sayfa {current} / {total} (%{percent})": "Processing: page {current} / {total} ({percent}%)",
  "Sayfa {current} / {total} (%{percent})": "Page {current} / {total} ({percent}%)",
  "Sayfa {current} / {total} dönüştürülüyor... (%{percent})": "Converting page {current} / {total}… ({percent}%)",
  "Sayfa {current} / {total} taranıyor...": "Scanning page {current} / {total}…",
  "Sayfa {current} / {total} ({done}/{count}) aktarılıyor": "Exporting page {current} / {total} ({done}/{count})",
  "İşlem büyük belgelerde daha uzun sürebilir.": "Large documents may take longer.",
  "Vazgeç / İptal Et": "Cancel",
  "Dönüştürme işlemi durduruldu ve iptal edildi": "Conversion stopped and cancelled",
  "Dönüştürme hatası: {error}": "Conversion error: {error}",
  "Dosya başka bir programda açık (!)": "The file is open in another program (!)",
  "Başarıyla dönüştürüldü: {name}": "Converted: {name}",
  "{format} olarak başarıyla dönüştürüldü: {name}": "Converted ({format}): {name}",
  "Sayfa {page} görsel olarak kaydedildi: {name}": "Page {page} saved as an image: {name}",
  "Microsoft Word Dönüşümü Yapıldı": "Converted to Microsoft Word",
  "Microsoft Excel Dönüşümü Yapıldı": "Converted to Microsoft Excel",
  "Microsoft PowerPoint Dönüşümü Yapıldı": "Converted to Microsoft PowerPoint",
  "Metin Belgesi Dönüşümü Yapıldı": "Converted to text document",
  "Görsel Dönüşüm Yapıldı": "Converted to images",

  // Converter view: from PDF
  "PDF Dönüştürücü": "PDF converter",
  "PDF belgelerinizi düzenlenebilir Office belgelerine veya görsellere dönüştürün; ya da dosyalarınızdan tek bir PDF oluşturun":
    "Convert PDFs to editable Office documents or images, or create a single PDF from your files",
  "PDF'ten Dönüştür": "Convert from PDF",
  "PDF'ye Dönüştür": "Convert to PDF",
  "Dönüştürülebilir Formatlar:": "Output formats:",
  "PDF belgenizi tam sayfa düzeni korumalı Word, PowerPoint sunumu, Excel tablosu, metin veya yüksek çözünürlüklü görsellere aktarın.":
    "Export your PDF to Word with the full page layout preserved, a PowerPoint presentation, an Excel spreadsheet, text or high-resolution images.",
  "Dönüştürmek istediğiniz PDF belgesini buraya sürükleyin veya seçin": "Drop the PDF to convert here or click to choose",
  "{n} sayfa yüklendi": { one: "{n} page loaded", other: "{n} pages loaded" },
  "Yerel ve Güvenli İşlem": "Local and secure processing",
  "Office & Metin": "Office & text",
  "Sayfa Görselleri (PNG/JPG)": "Page images (PNG/JPG)",
  "PDF'i Değiştir": "Change PDF",
  "PDF açılamadı: {error}": "Could not open the PDF: {error}",
  "Format:": "Format:",
  "JPG (Kompakt Boyut)": "JPG (compact size)",
  "Çözünürlük:": "Resolution:",
  "216 DPI (Önerilen / Yüksek)": "216 DPI (recommended / high)",
  "144 DPI (Orta Kalite)": "144 DPI (medium quality)",
  "72 DPI (Düşük / Hızlı)": "72 DPI (low / fast)",
  "300 DPI (Baskı Kalitesi)": "300 DPI (print quality)",
  "Seçili Sayfaları Dışa Aktar ({n})": "Export selected pages ({n})",
  "Dışa aktarmak için en az bir sayfa seçmelisiniz": "Select at least one page to export",
  "Görseller hazırlanıyor...": "Preparing images…",
  "Görsel oluşturulamadı": "Could not create the image",
  "{n} sayfa {format} ({dpi} DPI) olarak kaydedildi": {
    one: "{n} page saved as {format} ({dpi} DPI)",
    other: "{n} pages saved as {format} ({dpi} DPI)",
  },
  "{n} sayfa {format} olarak kaydedildi. {count} sayfa {dpi} DPI için çok büyük olduğundan daha düşük çözünürlükte kaydedildi (en düşük {lowest} DPI).":
    {
      one: "{n} page saved as {format}. Too large for {dpi} DPI and saved at a lower resolution: {count} (lowest {lowest} DPI).",
      other: "{n} pages saved as {format}. Too large for {dpi} DPI and saved at a lower resolution: {count} (lowest {lowest} DPI).",
    },

  // Converter view: to PDF
  "Desteklenen Dosya Formatları:": "Supported file formats:",
  "Görsellerinizi veya metin belgelerinizi sıralayarak yüksek çözünürlüklü tek bir PDF belgesi oluşturun.":
    "Arrange your images or text documents and create a single high-resolution PDF.",
  "PDF yapılacak görselleri veya metinleri buraya sürükleyin ya da seçin":
    "Drop the images or text files to turn into a PDF here or click to choose",
  "Desteklenmeyen dosya türü tespit edildi ({files}). Yalnızca görsel ve metin formatları kabul edilir.":
    "Unsupported file type ({files}). Only image and text formats are accepted.",
  "Farklı kategorideki dosyalar (görseller ile metin/tablo belgeleri) aynı anda karıştırılamaz. Lütfen tek bir kategori seçin.":
    "Different kinds of files (images and text/table documents) cannot be mixed. Please choose a single kind.",
  "Toplam {n} dosya eklendi": { one: "{n} file added", other: "{n} files added" },
  "Seçilenleri Sil ({n})": "Delete selected ({n})",
  "Tümünü Temizle": "Clear all",
  "PDF Oluştur ({n} Sayfa)": { one: "Create PDF ({n} page)", other: "Create PDF ({n} pages)" },
  "PDF oluşturuluyor...": "Creating PDF…",
  "PDF dosyası oluşturuluyor": "Creating the PDF file",
  "+ Daha Fazla Dosya Ekle (Sürükleyin veya tıklayın)": "+ Add more files (drop or click)",
  "{n} Dosya Taşınıyor": { one: "Moving {n} file", other: "Moving {n} files" },
  "Dosya Taşınıyor": "Moving file",
  "{ext} Belgesi": "{ext} document",
  "Dosyayı Seç": "Select file",
  "Büyük Önizleme": "Large preview",
  "Listeden Kaldır": "Remove from list",
  "Öne Taşı": "Move forward",
  "Arkaya Taşı": "Move back",
  "PDF Belgesi": "PDF document",
  "birlestirilmis_belge.pdf": "combined_document.pdf",
  "PDF Oluşturuldu": "PDF created",

  // Python setup card
  "Dönüştürme ortamı denetleniyor...": "Checking the conversion environment…",
  "Gelişmiş Ofis Dönüştürücü Motoru": "Advanced Office conversion engine",
  "Kurulum Tamamlandı!": "Setup complete!",
  "Dönüştürme Kütüphaneleri Eksik": "Conversion libraries are missing",
  "Bu Özellik İçin Python Gereklidir": "This feature needs Python",
  "PDF belgelerini, Word (.docx) ve PowerPoint (.pptx) office formatlarına kayıpsız ve koruyarak dönüştürmek için Python altyapısı kullanılmaktadır.":
    "Python is used to convert PDFs to the Word (.docx) and PowerPoint (.pptx) Office formats while preserving them without loss.",
  "%100 Güvenli, Yerel ve Bağımsız": "100% secure, local and independent",
  "Python, dünya çapında kabul görmüş resmi ve güvenli bir programlama aracıdır. Dönüştürme esnasında":
    "Python is an official, secure programming tool used worldwide. During conversion",
  "hiçbir dosyanız internete gönderilmez": "none of your files are sent to the internet",
  "; tüm işlem tamamen kendi bilgisayarınızın işlemcisinde gerçekleşir.":
    "; everything runs entirely on your own computer's processor.",
  "Adım 1: Python Altyapısını Kurun": "Step 1: Install Python",
  "Uygulama içinden tek tıkla arka planda kurabilir veya resmi web sitesinden indirebilirsiniz.":
    "Install it in the background with one click, or download it from the official website.",
  "Python Kuruluyor...": "Installing Python…",
  "Python'ı Otomatik Kur": "Auto-install Python",
  "python.org'dan İndir": "Download from python.org",
  "Python {version} Algılandı": "Python {version} detected",
  "Tüm dönüştürme kütüphaneleri hazır! Dönüştürme ekranı açılıyor...":
    "All conversion libraries are ready! Opening the converter…",
  "Gerekli dönüştürme paketleri arka planda kuruluyor, lütfen bekleyin...":
    "Installing the required conversion packages in the background, please wait…",
  "Ofis dönüşümü için gerekli kütüphaneleri tek tıkla tamamlayın.":
    "Add the libraries needed for Office conversion with one click.",
  "Tamamlandı!": "Done!",
  "Paketler Kuruluyor...": "Installing packages…",
  "Python İçin Paketleri Otomatik Kur": "Auto-install Python packages",
  "Kurulumu Tamamladım, Tekrar Denetle": "I finished the setup, check again",
  "Python Olmadan Excel veya Metne Dönüştür": "Convert to Excel or text without Python",
  "Python ve tüm dönüştürme paketleri hazır!": "Python and all conversion packages are ready!",
  "Henüz Python algılanamadı. Otomatik kurulumu başlatabilir veya python.org'dan indirebilirsiniz.":
    "Python was not detected yet. You can start the automatic installation or download it from python.org.",
  "Python ({version}) algılandı! Şimdi 'Python İçin Paketleri Otomatik Kur' butonuyla devam edebilirsiniz.":
    "Python ({version}) detected! You can now continue with the 'Auto-install Python packages' button.",
  "Python kurulumu tamamlandı! Şimdi dönüştürme paketlerini kurabilirsiniz.":
    "Python is installed! You can now install the conversion packages.",
  "Tüm dönüştürme paketleri başarıyla kuruldu!": "All conversion packages were installed!",
  "Paket kurulumu tamamlanamadı: {error}": "Package installation could not be completed: {error}",
};
