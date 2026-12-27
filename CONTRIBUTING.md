# Contributing to PDFkit

*[Türkçe açıklama aşağıda.](#katkıda-bulunma)*

Thanks for your interest! Every kind of help is welcome: bug reports, ideas, translations, documentation and code.

- **Found a bug or have an idea?** Open an [issue](https://github.com/Chady1Dev/PDFKit/issues). English and Turkish are both fine. Please do not attach PDFs with personal data.
- **Want to change something?** Small fixes can go straight into a pull request. For bigger changes, an issue first helps us talk it over.

## Running the project

You need Windows 10 or 11, Node.js, Rust and the Visual Studio C++ build tools. Python is only needed for Office conversion.

```bash
npm install
npm run tauri dev
```

These checks also run on GitHub for every pull request:

```bash
npx tsc --noEmit
npm run check:i18n
npm run check:svelte
cargo test --manifest-path src-tauri/Cargo.toml
python -m unittest discover -s tests -t .
```

More about the design is in [DOCUMENTATION.md](DOCUMENTATION.md) (Turkish).

## Good to know

PDFkit works offline and keeps documents on the user's computer, so changes should not add network access or telemetry. Contributions are published under the project's [AGPL-3.0 license](LICENSE).

---

# Katkıda Bulunma

İlginiz için teşekkürler! Hata bildirimi, fikir, çeviri, belge veya kod, her türlü katkıya açığız.

- **Hata mı buldunuz, fikriniz mi var?** Bir [issue](https://github.com/Chady1Dev/PDFKit/issues) açın. Türkçe yazabilirsiniz. Lütfen kişisel bilgi içeren PDF eklemeyin.
- **Bir şeyi değiştirmek mi istiyorsunuz?** Küçük düzeltmeler için doğrudan pull request gönderebilirsiniz. Büyük değişikliklerde önce bir issue açarsanız üzerine konuşabiliriz.

Projeyi çalıştırma ve test komutları yukarıda. PDFkit çevrimdışı çalışır ve belgeleri kullanıcının bilgisayarında tutar; bu yüzden değişiklikler ağ erişimi veya telemetri eklememelidir.
