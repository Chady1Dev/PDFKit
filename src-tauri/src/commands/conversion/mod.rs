//! PDFKit Modular Conversion Architecture
//! Common types, cancellation tracking, XML escaping, and Python process execution.

pub mod docx;
pub mod pptx;
pub mod xlsx;
pub mod txt;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use crate::error::PdfError;

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct PageTextData {
    pub page: u32,
    pub text: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct ConversionProgress {
    pub current: u32,
    pub total: u32,
    pub percent: u32,
    pub stage: String,
}

pub static ACTIVE_CONVERSION_PID: AtomicU32 = AtomicU32::new(0);
pub static CANCELLATION_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Cancels any currently executing conversion subprocess.
pub fn cancel_conversion() -> Result<(), PdfError> {
    CANCELLATION_REQUESTED.store(true, Ordering::SeqCst);
    let pid = ACTIVE_CONVERSION_PID.swap(0, Ordering::SeqCst);
    if pid != 0 {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .creation_flags(0x08000000)
                .output();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .output();
        }
    }
    Ok(())
}

/// Helper function to escape XML special characters and strip illegal XML 1.0 control codes.
pub fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        let code = c as u32;
        // Valid XML 1.0 characters: 0x9 (tab), 0xA (LF), 0xD (CR), 0x20..=0xD7FF, 0xE000..=0xFFFD, 0x10000..=0x10FFFF
        if code != 0x9 && code != 0xA && code != 0xD
            && !(0x20..=0xD7FF).contains(&code)
            && !(0xE000..=0xFFFD).contains(&code)
            && !(0x10000..=0x10FFFF).contains(&code)
        {
            continue;
        }
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// Locates the Python conversion entrypoint script.
pub fn find_python_script(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;

    // 1. Check in packaged resource directory
    if let Ok(res_dir) = app.path().resource_dir() {
        let candidates = [
            res_dir.join("scripts").join("python_engine").join("dispatcher.py"),
            res_dir.join("python_engine").join("dispatcher.py"),
            res_dir.join("scripts").join("pdf2docx_engine.py"),
            res_dir.join("pdf2docx_engine.py"),
        ];
        for c in &candidates {
            if c.exists() {
                return Ok(c.clone());
            }
        }
    }

    // 2. Check relative to current executable
    if let Ok(exe_dir) = std::env::current_exe().map(|p| p.parent().unwrap_or(Path::new(".")).to_path_buf()) {
        let candidates = [
            exe_dir.join("scripts").join("python_engine").join("dispatcher.py"),
            exe_dir.join("python_engine").join("dispatcher.py"),
            exe_dir.join("PDFKit").join("src-tauri").join("scripts").join("python_engine").join("dispatcher.py"),
            exe_dir.join("PDFKit").join("scripts").join("python_engine").join("dispatcher.py"),
            exe_dir.join("scripts").join("pdf2docx_engine.py"),
            exe_dir.join("pdf2docx_engine.py"),
            exe_dir.join("..").join("..").join("python_engine").join("dispatcher.py"),
            exe_dir.join("..").join("..").join("src-tauri").join("scripts").join("pdf2docx_engine.py"),
            exe_dir.join("..").join("src-tauri").join("scripts").join("pdf2docx_engine.py"),
            exe_dir.join("..").join("src-tauri").join("scripts").join("python_engine").join("dispatcher.py"),
        ];
        for c in &candidates {
            if c.exists() {
                return Ok(c.clone());
            }
        }
    }

    // 3. Fallback dev paths (debug builds only so production never loads from untrusted CWD)
    #[cfg(debug_assertions)]
    {
        let dev_candidates = [
            "PDFKit/src-tauri/scripts/python_engine/dispatcher.py",
            "PDFKit/scripts/python_engine/dispatcher.py",
            "python_engine/dispatcher.py",
            "src-tauri/scripts/python_engine/dispatcher.py",
            "src-tauri/scripts/pdf2docx_engine.py",
            "scripts/pdf2docx_engine.py",
            "../python_engine/dispatcher.py",
            "../src-tauri/scripts/pdf2docx_engine.py",
        ];
        for p in &dev_candidates {
            if Path::new(p).exists() {
                return Ok(PathBuf::from(p));
            }
        }
    }

    Err("Dönüştürme modülü scripti bulunamadı".to_string())
}

/// Executes the isolated Python engine for the requested target format.
pub fn run_python_engine(
    app: &tauri::AppHandle,
    input_pdf: &str,
    output_path: &str,
    format: &str,
) -> Result<(), String> {
    use tauri::Emitter;
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    CANCELLATION_REQUESTED.store(false, Ordering::SeqCst);

    // Verify input file access and check sharing locks
    if let Err(e) = std::fs::File::open(input_pdf) {
        #[cfg(target_os = "windows")]
        if e.raw_os_error() == Some(32) {
            return Err("Dosya başka bir programda açık (!)".to_string());
        }
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            return Err("Dosya başka bir programda açık (!)".to_string());
        }
    }

    // Verify output destination writeability
    if Path::new(output_path).exists() {
        if let Err(e) = std::fs::OpenOptions::new().write(true).open(output_path) {
            #[cfg(target_os = "windows")]
            if e.raw_os_error() == Some(32) {
                return Err("Dosya başka bir programda açık (!)".to_string());
            }
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                return Err("Dosya başka bir programda açık (!)".to_string());
            }
        }
    }

    let script = find_python_script(app)?;
    let python_candidates = get_python_candidates();
    let mut last_error_message = None;

    for py in &python_candidates {
        if CANCELLATION_REQUESTED.load(Ordering::SeqCst) {
            if Path::new(output_path).exists() {
                let _ = std::fs::remove_file(output_path);
            }
            return Err("Dönüştürme işlemi iptal edildi.".to_string());
        }

        let mut cmd = std::process::Command::new(py);
        cmd.arg("-u")
            .arg(&script)
            .arg("--input")
            .arg(input_pdf)
            .arg("--output")
            .arg(output_path)
            .arg("--format")
            .arg(format)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("PYTHONIOENCODING", "utf-8");

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => continue,
        };

        ACTIVE_CONVERSION_PID.store(child.id(), Ordering::SeqCst);

        // Drain stderr on its own thread so a chatty library can never block the pipe.
        // Its last line explains crashes that happen before the engine can report JSON.
        let stderr_reader = child.stderr.take().map(|stderr| {
            std::thread::spawn(move || last_non_empty_line(BufReader::new(stderr)))
        });
        let mut engine_error: Option<String> = None;

        let app_clone = app.clone();
        if let Some(stdout) = child.stdout.take() {
            let reader = BufReader::new(stdout);
            for line in reader.lines().flatten() {
                if let Ok(progress) = serde_json::from_str::<ConversionProgress>(&line) {
                    let _ = app_clone.emit("conversion-progress", &progress);
                } else if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line) {
                    if val.get("type").and_then(|t| t.as_str()) == Some("error") {
                        if let Some(msg) = val.get("message").and_then(|m| m.as_str()) {
                            engine_error = Some(msg.to_string());
                        }
                    }
                }
            }
        }

        let status = child.wait();
        ACTIVE_CONVERSION_PID.store(0, Ordering::SeqCst);
        let stderr_line = stderr_reader.and_then(|t| t.join().ok()).flatten();

        if CANCELLATION_REQUESTED.load(Ordering::SeqCst) {
            if Path::new(output_path).exists() {
                let _ = std::fs::remove_file(output_path);
            }
            return Err("Dönüştürme işlemi iptal edildi.".to_string());
        }

        match status {
            Ok(s) if s.success() => {
                if Path::new(output_path).exists()
                    && std::fs::metadata(output_path).map(|m| m.len() > 0).unwrap_or(false)
                {
                    return Ok(());
                }
            }
            _ => {}
        }

        // Another interpreter can only help when this one is missing a package. A real
        // conversion error would just repeat for every Python found on the system.
        let error = engine_error.or(stderr_line);
        let missing_package = error.as_deref().map_or(true, is_missing_package_error);
        if error.is_some() {
            last_error_message = error;
        }
        if !missing_package {
            break;
        }
    }

    if CANCELLATION_REQUESTED.load(Ordering::SeqCst) {
        if Path::new(output_path).exists() {
            let _ = std::fs::remove_file(output_path);
        }
        return Err("Dönüştürme işlemi iptal edildi.".to_string());
    }

    if let Some(err) = last_error_message {
        return Err(err);
    }

    Err("Gelişmiş motor başlatılamadı. Word ve PowerPoint dönüşümleri için sisteminizde Python 3.10+ ve gerekli kütüphanelerin (pymupdf, pdf2docx, python-docx, python-pptx, xlsxwriter) kurulu olduğundan emin olun.".to_string())
}

/// Reads a stream to the end and returns its last non-empty line.
fn last_non_empty_line(mut reader: impl std::io::BufRead) -> Option<String> {
    let mut last = None;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return last,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf).trim().to_string();
                if !line.is_empty() {
                    last = Some(line);
                }
            }
        }
    }
}

/// True when the interpreter itself is unusable (no package, Microsoft Store stub, ...).
fn is_missing_package_error(message: &str) -> bool {
    message.contains("No module named")
        || message.contains("ModuleNotFoundError")
        || message.contains("Microsoft Store")
}

/// Returns candidate Python commands and direct executable paths (in case Python was installed while PDFKit was already running and PATH is not yet refreshed in process memory).
pub fn get_python_candidates() -> Vec<String> {
    let mut candidates = vec![
        "py".to_string(),
        "python".to_string(),
        "python3".to_string(),
    ];

    #[cfg(target_os = "windows")]
    {
        if Path::new(r"C:\Windows\py.exe").exists() {
            candidates.push(r"C:\Windows\py.exe".to_string());
        }
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            let launcher = Path::new(&local_app_data).join(r"Programs\Python\Launcher\py.exe");
            if launcher.exists() {
                candidates.push(launcher.to_string_lossy().into_owned());
            }
            let py_root = Path::new(&local_app_data).join(r"Programs\Python");
            if let Ok(entries) = std::fs::read_dir(&py_root) {
                let mut found_dirs: Vec<_> = entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("Python3"))
                    .collect();
                found_dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
                for entry in found_dirs {
                    let exe = entry.path().join("python.exe");
                    if exe.exists() {
                        candidates.push(exe.to_string_lossy().into_owned());
                    }
                }
            }
        }
        if let Ok(prog_files) = std::env::var("ProgramFiles") {
            let pf_root = Path::new(&prog_files);
            if let Ok(entries) = std::fs::read_dir(pf_root) {
                let mut found_dirs: Vec<_> = entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("Python3"))
                    .collect();
                found_dirs.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
                for entry in found_dirs {
                    let exe = entry.path().join("python.exe");
                    if exe.exists() {
                        candidates.push(exe.to_string_lossy().into_owned());
                    }
                }
            }
        }
    }

    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_last_non_empty_stderr_line() {
        let data = b"Traceback (most recent call last):\n  File x\nSyntaxError: bad\n\n";
        assert_eq!(last_non_empty_line(&data[..]).as_deref(), Some("SyntaxError: bad"));
        assert_eq!(last_non_empty_line(&b""[..]), None);
    }

    #[test]
    fn only_missing_packages_try_the_next_python() {
        assert!(is_missing_package_error("No module named 'pymupdf'"));
        assert!(!is_missing_package_error("SyntaxError: source code string cannot contain null bytes"));
    }
}
