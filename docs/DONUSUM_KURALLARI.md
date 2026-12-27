# PDF → Word / PowerPoint Dönüşüm Kuralları

Word ve PowerPoint aynı analizden beslenir: `layout/analyze.py` sayfayı `layout/model.py` içindeki modele çevirir, `converters/docx` ve `converters/pptx` yalnızca bu modeli yazar. Bir hata tek bir dosyaya özel koşulla değil, buradaki kuralın düzeltilmesiyle giderilir. Kodda dosya adı, belirli bir kelime veya belirli bir belgeye özgü ölçü aranmaz.

Öncelik sırası: **hiçbir içerik kaybolmaz → içerik üst üste binmez → sayfa sayısı korunur → yerleşim korunur → kolay düzenlenir → görünüş birebir benzer.**

| No | Konu | Kural |
| :-- | :--- | :--- |
| F1 | Yazı tipi | Çıktıda yalnızca Windows'ta her zaman bulunan üç aile kullanılır: serifsiz → **Arial**, serifli → **Times New Roman**, eş aralıklı → **Courier New**. PDF'teki font adı çıktıya hiç yazılmaz. |
| F2 | Aile seçimi | Önce font adı, sonra font bayrakları, sonra harf genişlikleri. Hiçbiri sonuç vermezse Arial. |
| F3 | Kalın / italik | Font adı, bayrak, ağırlık veya eğim bilgisinden bulunur ve korunur. |
| F4 | Satır genişliği | Yeni fontla ölçülen satır, harf aralığı veya yatay ölçekle PDF'teki genişliğine getirilir. Önce aralık (en çok ±%4 punto), yetmezse yatay ölçek (%80–%115), o da yetmezse punto küçültülür. |
| F5 | Sembol | Sembol fontlarındaki karakterler Unicode karşılığına çevrilir. Karşılığı yoksa simge resim olur. |
| M1 | Paragraf | Aynı sütunda, aynı hizada ve düzenli aralıkla gelen satırlar tek paragraftır. |
| M2 | Satır sonu | Yazı, hedef genişlikte aynı yerden kırılıyorsa satır sonu eklenmez. Kırılmıyorsa eklenir. |
| M3 | Satır aralığı | PDF'ten ölçülen kesin değer yazılır; yazı tipinin kendi aralığına bırakılmaz. |
| M4 | Hizalama | Sol, orta, sağ ve iki yana yaslı, satır kenarlarından ölçülür. Tek satırlık metin, kanıt yoksa soldadır. |
| M5 | Liste | İşaret veya numara ile metin arası sekme ve asılı girinti ile kurulur, boşlukla değil. |
| M6 | Görünmeyen metin | Tamamen saydam metin ve tarama altındaki OCR katmanı görünür yazı olarak çıkmaz. |
| S1 | Sütun | Dikey boşluk en az birkaç satır boyunca sürüyorsa sayfa sütunlara ayrılır. Okuma sırası sütun sütundur. |
| S2 | Üst / alt bilgi | Sayfanın kenarında tekrarlanan içerik gövdeyi aşağı itmez, kendi yerinde durur. |
| S3 | Sayfa | PDF'in her sayfası çıktıda tam bir sayfadır. Sayfa boyutu ve yönü korunur. |
| T1 | Çizgili tablo | Birbirini kesen çizgiler hücre oluşturuyorsa gerçek tablo yapılır; birleşik hücreler, kenarlıklar ve dolgular korunur. |
| T2 | Çizgisiz tablo | En az 3 satır ve 2 sütun aynı hizadaysa ve metin sütunu değilse tablo sayılır. Şüphede tablo yapılmaz. |
| T3 | Tablo ölçüsü | Satır yüksekliği ve sütun genişliği PDF'ten yazılır. Hücre metni hücreye sığdırılır, tablo sayfayı itmez. |
| R1 | Resim | Orijinal çözünürlükte, sayfadaki yerinde ve boyutunda durur. Metni itmez. |
| R2 | Kırpma | Yuvarlak veya kesilmiş resim aynı görünür (saydamlıkla). |
| R3 | Çizim | Çizgi ve dikdörtgen gerçek şekil olur. Karmaşık çizim yalnızca kendi alanı kadar resim olur ve **içinde metin bulunmaz**; metin üstte düzenlenebilir kalır. |
| R4 | Katman | Sıra PDF'teki gibidir. Bir resim, PDF'te üstünde olmadığı bir yazıyı kapatamaz. |
| R5 | Filigran | Açılı, soluk metin gövdeden ayrılır; açısı, rengi ve saydamlığıyla arkada durur. |
| E1 | Emniyet | Bir bölge çözülemezse sayfa düşürülmez: metin kendi yerinde metin kutusu olur, geri kalan resim olur. |
| E2 | Taranmış sayfa | Metni olmayan sayfa tam sayfa resimdir. Yazıya çevirmek OCR aracının işidir. |

Yeni bir kural eklemeden önce bütün ölçüm seti yeniden puanlanır. Bir dosyayı iyileştirip başkalarını kötüleştiren değişiklik alınmaz.
