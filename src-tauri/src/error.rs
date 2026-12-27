use serde::Serialize;

/// Unified error type for all PDF operations.
///
/// Serialized to a plain string for the frontend so the IPC boundary stays
/// simple and type-safe on the Rust side.
#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error("{}", format_io_error(.0))]
    Io(#[from] std::io::Error),

    #[error("PDF işlenemedi: {0}")]
    Lopdf(#[from] lopdf::Error),

    #[error("Dosya bozuk veya geçerli bir PDF değil.")]
    Damaged,

    #[error("Office dosyası oluşturulamadı: {0}")]
    Zip(#[from] zip::result::ZipError),

    // The UI recognises these two by the word "parola", see `isPasswordError` in api.ts.
    #[error("Belge parola korumalı.")]
    Encrypted,

    #[error("Parola yanlış.")]
    WrongPassword,

    #[error("Bu belgenin eski tür şifrelemesi bu parolayla çözülemiyor. Açılış parolasını deneyin; parolada Türkçe harf varsa şifreyi başka bir programla kaldırın.")]
    UnsupportedPassword,

    #[error("Geçersiz sayfa aralığı: {start}-{end} (belgenin sayfa sayısı: {page_count}).")]
    InvalidRange {
        start: u32,
        end: u32,
        page_count: u32,
    },

    #[error("Geçersiz döndürme açısı: {0}.")]
    InvalidAngle(i64),

    #[error("Belgede {page}. sayfa yok (sayfa sayısı: {page_count}).")]
    PageOutOfBounds { page: u32, page_count: u32 },

    #[error("En az {0} dosya gerekli.")]
    NotEnoughInputs(usize),

    #[error("Yazılacak geçerli sayfa yok.")]
    EmptyOutput,

    #[error("Görsel açılamadı: {0}")]
    Image(String),

    #[error("İşlem beklenmedik şekilde durdu: {0}")]
    TaskJoin(String),

    #[error("{0}")]
    Custom(String),
}

impl PdfError {
    /// Says which of several input files the error is about. The UI translates
    /// the part after the name, see `translate` in i18n/index.ts.
    pub fn in_file(self, path: &std::path::Path) -> Self {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        Self::Custom(format!("\"{name}\": {self}"))
    }
}

impl Serialize for PdfError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

fn format_io_error(err: &std::io::Error) -> String {
    #[cfg(target_os = "windows")]
    {
        if err.raw_os_error() == Some(32) {
            return "Dosya başka bir programda açık (!)".to_string();
        }
    }
    if err.kind() == std::io::ErrorKind::PermissionDenied {
        return "Dosya başka bir programda açık (!)".to_string();
    }
    format!("Dosya okuma/yazma hatası: {}", err)
}

