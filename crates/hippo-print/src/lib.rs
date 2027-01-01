//! Printing glue (isolated OS crate, `docs/FEATURES.md` P1): GPUI has no
//! print API, so this crate is the one place that talks to the platform
//! print spooler. Nothing else in the workspace may shell out.
//!
//! Unix (Linux/macOS): CUPS — jobs are sent with `lp`, printers listed with
//! `lpstat`. Arguments are passed as argv (never a shell string), so titles
//! and paths need no quoting.
//!
//! Windows: not yet wired (the system print dialog + GDI path is owed work
//! tracked in `docs/FEATURES.md`); calls return [`PrintError::Unsupported`]
//! honestly instead of pretending.

use std::path::Path;
use std::process::Command;

#[derive(Debug, thiserror::Error)]
pub enum PrintError {
    #[error("printing is not available on this platform yet")]
    Unsupported,
    #[error("CUPS `lp`/`lpstat` not found (install cups-client / CUPS)")]
    NoCups,
    #[error("print job failed: {0}")]
    Failed(String),
    #[error("input is not a file: {0}")]
    NotAFile(String),
}

/// Whether a real print path exists on this platform.
pub const SUPPORTED: bool = cfg!(unix);

/// Build the `lp` argv for one whole-document job. Pure, so the argument
/// shape is unit-testable without a spooler. `printer = None` uses the
/// system default.
pub fn lp_args(path: &Path, title: &str, printer: Option<&str>) -> Vec<String> {
    let mut args = vec!["-t".to_string(), sanitize_title(title)];
    if let Some(p) = printer {
        args.push("-d".to_string());
        args.push(p.to_string());
    }
    args.push(path.to_string_lossy().into_owned());
    args
}

/// Job titles go to the spooler; strip control characters so a hostile
/// document title cannot forge extra jobs or log lines.
fn sanitize_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Hippocodex".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

/// Print one existing PDF file (whole document) via CUPS on Unix.
pub fn print_pdf(path: &Path, title: &str, printer: Option<&str>) -> Result<(), PrintError> {
    #[cfg(unix)]
    {
        if !path.is_file() {
            return Err(PrintError::NotAFile(path.display().to_string()));
        }
        let out = Command::new("lp")
            .args(lp_args(path, title, printer))
            .output()
            .map_err(|_| PrintError::NoCups)?;
        if out.status.success() {
            Ok(())
        } else {
            Err(PrintError::Failed(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ))
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, title, printer);
        Err(PrintError::Unsupported)
    }
}

/// Known printers (`lpstat -e`, one per line) on Unix.
pub fn printers() -> Result<Vec<String>, PrintError> {
    #[cfg(unix)]
    {
        let out = Command::new("lpstat")
            .arg("-e")
            .output()
            .map_err(|_| PrintError::NoCups)?;
        if !out.status.success() {
            return Err(PrintError::Failed(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect())
    }
    #[cfg(not(unix))]
    {
        Err(PrintError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lp_args_shape() {
        let args = lp_args(Path::new("/tmp/a b.pdf"), "My Doc\n# forged", None);
        assert_eq!(args, vec!["-t", "My Doc # forged", "/tmp/a b.pdf"]);
        let args = lp_args(Path::new("/tmp/x.pdf"), "", Some("Office"));
        assert_eq!(args[0], "-t");
        assert_eq!(args[1], "Hippocodex");
        assert_eq!(args[2], "-d");
        assert_eq!(args[3], "Office");
        assert_eq!(args[4], "/tmp/x.pdf");
    }

    #[test]
    fn print_missing_file_is_an_error_not_a_panic() {
        assert!(matches!(
            print_pdf(Path::new("/nonexistent/hippo-print-test.pdf"), "t", None),
            Err(PrintError::NotAFile(_)) | Err(PrintError::Unsupported)
        ));
    }
}
