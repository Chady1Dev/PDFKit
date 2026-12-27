import type { Translation } from "../index";

export const editor: Record<string, Translation> = {
  // Tabs and dialogs of EditorView
  "Kaydedilmemiş değişiklikler var": "Unsaved changes",
  "Sekmeyi Kapat": "Close tab",
  "Yeni PDF Aç": "Open new PDF",
  "Düzenlemek istediğiniz PDF'i buraya sürükleyin veya seçin": "Drag the PDF you want to edit here or choose one",
  "Kalıcı Sansür Onayı": "Confirm permanent redaction",
  "Bu PDF'te Sansür uygulanan yerler tekrar düzenlenemez - Sansür kaldırılamaz. Kabul ediyor musunuz?":
    "Redacted areas of this PDF can't be edited again, and the redaction can't be removed. Do you accept this?",
  "Kabul Ediyorum ve Kaydet": "Accept and save",
  "Belgeyi Kapatmak İstiyor musunuz?": "Close the document?",
  "Bu belgede kaydedilmemiş düzenlemeleriniz var. Kaydetmeden kapatırsanız değişiklikler kaybolacaktır.":
    "You have unsaved edits in this document. If you close it without saving, the changes will be lost.",
  "Kaydetmeden Kapat": "Close without saving",

  "Dosya Korumasız Kaydedilecek": "The file will be saved without protection",
  "Bu PDF parola veya izin kısıtlamasıyla korunuyor. Düzenlediğiniz dosya bu koruma olmadan kaydedilir; eline geçen herkes açıp değiştirebilir. Kaydettikten sonra \"Şifrele\" aracıyla yeniden parola koyabilirsiniz.":
    "This PDF is protected by a password or by restrictions. Your edited file will be saved without them, so anyone who gets it can open and change it. After saving, you can set a password again with the \"Encrypt\" tool.",
  "Korumasız Kaydet": "Save without protection",
  "Kaydedilecek yeni bir değişiklik yok.": "There are no new changes to save.",
  "{name} başka bir sekmede açık. O sekmeyi kapatın veya farklı bir ad seçin.":
    "{name} is open in another tab. Close that tab or choose a different name.",
  "{name} kaydedildi ama yeniden açılamadı. Sekme kapatıldı; dosyayı tekrar açabilirsiniz.":
    "{name} was saved but could not be opened again. The tab was closed; you can reopen the file.",
  "{name} açılamadı: {error}": "Could not open {name}: {error}",
  "Dosya bozuk veya geçerli bir PDF değil.": "The file is damaged or not a valid PDF.",

  // Toolbar: tools
  "Kenar Çubuğunu Gizle": "Hide sidebar",
  "Kenar Çubuğunu Göster": "Show sidebar",
  "Seç": "Select",
  "Seç / Taşı (Çoklu seçim için CTRL + Tık)": "Select / move (Ctrl + click to select several)",
  "Metin Ekle": "Add text",
  "Kalem": "Pen",
  "Serbest Kalem": "Freehand pen",
  "Vurgula": "Highlight",
  "Seçili metni sarı ile vurgula": "Highlight the selected text in yellow",
  "Fosforlu Vurgulayıcı": "Highlighter",
  "Vurgulama ve Metin Biçimlendirme Seçenekleri": "Highlighting and text markup options",
  "Fosforlu Kalem": "Highlighter",
  "Seçili Metin İçin": "For selected text",
  "Metni Vurgula": "Highlight text",
  "Altını Çiz": "Underline",
  "Üstünü Çiz": "Strikethrough",
  "Silgi": "Eraser",
  "Silgi Modu ve Boyut Ayarları": "Eraser mode and size settings",
  "Silgi Modu": "Eraser mode",
  "Bölgesel": "Object",
  "Çizilen objeyi tek tıkla siler": "Deletes a drawn object with one click",
  "Hassas": "Precise",
  "Kendi çizimlerinizi fırçayla siler": "Erases your own drawings with a brush",
  "Daksil": "Whiteout",
  "Alanı beyazlatır (görsel gizler, metin altta kalır)":
    "Paints the area white (only hides it, the text stays underneath)",
  "Silgi Boyutu:": "Eraser size:",
  "Şekil Seçenekleri (Kutu, Daire, Ok, Çizgi)": "Shape options (box, circle, arrow, line)",
  "Kutu": "Box",
  "Kutu (Dörtgen) Çiz": "Draw a box (rectangle)",
  "Daire": "Circle",
  "Daire Çiz": "Draw a circle",
  "Ok": "Arrow",
  "Ok Çiz": "Draw an arrow",
  "Çizgi": "Line",
  "Çizgi Çiz": "Draw a line",
  "Sansür": "Redact",
  "Sansürle / Karart (Özel verileri gizle)": "Redact / black out (hide private data)",
  "Bu belgedeki filigran zaten temizlendi (Eski haline dönmek için Ctrl+Z yapabilirsiniz)":
    "The watermark has already been removed from this document (press Ctrl+Z to restore it)",
  "E-İmza": "E-signature",
  "E-İmza / Mali Mühür sertifika detaylarını görüntüle": "View e-signature / fiscal seal certificate details",

  // These toolbar buttons have no room for the usual "Signature" and "Remove watermark".
  "İmza##button": "Sign",
  "Filigranı Kaldır##button": "Clear watermark",
  "Filigran Kaldırıldı##button": "Removed",

  // Toolbar: style
  "Dikdörtgen rengi": "Rectangle color",
  "Daire rengi": "Circle color",
  "Ok rengi": "Arrow color",
  "Çizgi rengi": "Line color",
  "Metin rengi": "Text color",
  "Kalem rengi": "Pen color",
  "Stil ve Renk": "Style and color",
  "Renk ve Çizim Stili Paneli": "Color and drawing style panel",
  "Stil": "Style",
  "Doldur": "Fill",
  "Kenarlık": "Border",
  "Saydam (İçini Doldurma)": "Transparent (no fill)",
  "Çizgi Kalınlığı": "Line width",
  "Opaklık": "Opacity",

  // Toolbar: editing, search, print
  "Geri Al (Ctrl+Z)": "Undo (Ctrl+Z)",
  "Yinele (Ctrl+Y)": "Redo (Ctrl+Y)",
  "{n} nesneyi sil (Delete)": { one: "Delete {n} object (Delete)", other: "Delete {n} objects (Delete)" },
  "Seçili objeyi sil (Delete)": "Delete the selected object (Delete)",
  "Bu sayfadaki çizimleri temizle": "Clear the drawings on this page",
  "Sayfayı Temizle": "Clear page",
  "Belge İçi Arama (Ctrl+F)": "Search in document (Ctrl+F)",
  "Yazdır (Ctrl+P)": "Print (Ctrl+P)",

  // Toolbar: zoom, reading mode, save
  "Uzaklaştır (Ctrl+-)": "Zoom out (Ctrl+-)",
  "Yakınlaştır (Ctrl++)": "Zoom in (Ctrl++)",
  "Yakınlaştırmayı varsayılana sıfırla (%150)": "Reset zoom to the default (150%)",
  "Yakınlaştırma ve Sığdırma Seçenekleri": "Zoom and fit options",
  "Sığdırma": "Fit",
  "Ön Ayarlar": "Presets",
  "Okuma Modu / Tam Ekran (F11)": "Reading mode / full screen (F11)",
  "Dışa Aktarma ve Farklı Kaydet Seçenekleri": "Export and save as options",
  "Kaydet (Ctrl+S)": "Save (Ctrl+S)",
  "Kaydediliyor...": "Saving…",
  "Dönüştür (DOCX, XLSX, Görsel...)": "Convert (DOCX, XLSX, images…)",
  "PDF'i farklı dosya formatlarına aktar": "Export the PDF to other file formats",
  "Farklı Kaydet (PDF)...": "Save as (PDF)…",
  "Yeni dosya adı ile kaydet (Ctrl+Shift+S)": "Save with a new file name (Ctrl+Shift+S)",
  "Yazdır...": "Print…",
  "Yazıcıya gönder (Ctrl+P)": "Send to a printer (Ctrl+P)",

  // Page area and page bar
  "Metin yazın...": "Type text…",
  "Onayla (Enter)": "Confirm (Enter)",
  "İptal (Esc)": "Cancel (Esc)",
  "Önceki": "Previous",
  "Sonraki": "Next",
  "Çıkış (Esc)": "Exit (Esc)",
  "Okuma modundan çık (Esc)": "Exit reading mode (Esc)",
  "{n} düzenleme": { one: "{n} edit", other: "{n} edits" },
  "Sayfa {page} yükleniyor...": "Loading page {page}…",
  "{page}. sayfaya git": "Go to page {page}",
  "Bağlantı": "Link",

  // Selected text
  "Seçili metni vurgula": "Highlight the selected text",
  "Seçili metnin altını çiz": "Underline the selected text",
  "Seçili metnin üstünü çiz": "Strike through the selected text",
  "Kopyala": "Copy",
  "Panoya kopyala (Ctrl+C)": "Copy to clipboard (Ctrl+C)",
  "Metin vurgulandı": "Text highlighted",
  "Metnin altı çizildi": "Text underlined",
  "Metnin üstü çizildi": "Text struck through",
  "Metin kopyalandı": "Text copied",

  // Search bar
  "PDF içinde ara...": "Search in PDF…",
  "Aranıyor...": "Searching…",
  "0 sonuç": "0 results",
  "Büyük/küçük harf duyarlı: Açık": "Case sensitive: on",
  "Büyük/küçük harf duyarlı: Kapalı": "Case sensitive: off",
  "Önceki Eşleşme (Shift+Enter)": "Previous match (Shift+Enter)",
  "Sonraki Eşleşme (Enter)": "Next match (Enter)",
  "Aramayı Kapat (Esc)": "Close search (Esc)",

  // Watermark removal
  "Belgedeki tüm filigranları ve damgaları temizler.": "Removes all watermarks and stamps from the document.",
  "Bu işlem belgedeki tüm çapraz filigranları, damgaları ve şeffaf işaretleri otomatik olarak temizler. Devam etmek istiyor musunuz?":
    "This automatically removes all diagonal watermarks, stamps and transparent marks from the document. Do you want to continue?",
  "Temizleniyor...": "Removing…",
  "Filigran kaldırıldı! Gerekirse 'Geri Al' (Ctrl+Z) ile eski haline döndürebilirsiniz.":
    "Watermark removed! If needed, you can restore it with 'Undo' (Ctrl+Z).",
  "Filigran kaldırılamadı: {error}": "Could not remove the watermark: {error}",
  "Filigran kaldırma işlemi geri alındı (orijinal filigran geri yüklendi).":
    "Watermark removal undone (the original watermark was restored).",
  "Filigran kaldırma işlemi yinelendi.": "Watermark removal repeated.",
  "Yinelenemedi: {error}": "Could not redo: {error}",

  // Annotations and links
  "{n} nesne kopyalandı (Ctrl+V ile çoğaltın)": {
    one: "{n} object copied (press Ctrl+V to duplicate it)",
    other: "{n} objects copied (press Ctrl+V to duplicate them)",
  },
  "{n} nesne çoğaltıldı": { one: "{n} object duplicated", other: "{n} objects duplicated" },
  "Nesneler {page}. sayfanın ortasına taşındı": "Objects moved to the middle of page {page}",
  "İmza eklendi. Sürükleyerek dilediğiniz yere taşıyabilirsiniz.": "Signature added. Drag it to where you want it.",
  "{page}. sayfaya gidildi": "Jumped to page {page}",
  "Güvenlik koruması: Güvenli olmayan bağlantı engellendi.": "Security protection: an unsafe link was blocked.",
  "Güvenlik koruması: Geçersiz veya güvenli olmayan bağlantı engellendi.":
    "Security protection: an invalid or unsafe link was blocked.",
  "Sıfır-Ağ Koruması: Harici bağlantı açılmadı, panoya kopyalandı ({host})":
    "Zero-network protection: the external link was not opened but copied to the clipboard ({host})",
};
