use crate::error::{MakeyError, MakeyResult};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique temporary directory created atomically via `create_dir` and cleaned
/// up automatically on drop. Avoids predictable temp paths and pre-delete races.
#[derive(Debug)]
pub struct ScopedTempDir {
    path: PathBuf,
}

impl ScopedTempDir {
    pub fn new(prefix: &str) -> MakeyResult<Self> {
        let safe_prefix: String = prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(32)
            .collect();
        let prefix_part = if safe_prefix.is_empty() {
            "makey"
        } else {
            &safe_prefix
        };
        let base = std::env::temp_dir();
        let pid = std::process::id();

        for _ in 0..32 {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let candidate = base.join(format!("{prefix_part}-{pid}-{nanos}-{seq}"));
            match std::fs::create_dir(&candidate) {
                Ok(()) => return Ok(Self { path: candidate }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(MakeyError::Io(err)),
            }
        }

        Err(MakeyError::InvalidInput(
            "failed to allocate unique temporary directory".to_string(),
        ))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScopedTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Validates safe identifier strings (e.g. `project_id`) used in filenames:
/// non-empty, `<= 64` bytes, strictly ASCII `[a-zA-Z0-9_-]`.
pub fn validate_safe_identifier(id: &str) -> MakeyResult<()> {
    if id.is_empty() || id.len() > 64 {
        return Err(MakeyError::InvalidInput(format!(
            "identifier '{id}' must be between 1 and 64 ASCII characters"
        )));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(MakeyError::InvalidInput(format!(
            "identifier '{id}' contains disallowed characters; only ASCII [A-Za-z0-9_-] are permitted"
        )));
    }
    Ok(())
}

/// Sanitizes free-form text before embedding into generated comments, STL headers,
/// OpenSCAD comments, or FreeCAD docstrings so newlines/quotes cannot break syntax.
pub fn sanitize_comment_text(input: &str) -> String {
    let cleaned: String = input
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '"' | '\'' | '\\' | '`' | '\r' | '\n'))
        .take(128)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "makey-artifact".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Escapes special XML/SVG characters cleanly.
pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_identifiers_and_sanitizes_comments() {
        assert!(validate_safe_identifier("fleet-lantern-carrier").is_ok());
        assert!(validate_safe_identifier("../escape").is_err());
        assert!(validate_safe_identifier("foo/bar").is_err());
        assert!(validate_safe_identifier("").is_err());

        let inj = "Knob\n\"\"\"\nimport os; os.system('id')\n#";
        let safe = sanitize_comment_text(inj);
        assert!(!safe.contains('\n'));
        assert!(!safe.contains('"'));
        assert!(!safe.contains('\''));
        assert_eq!(xml_escape("<a&\"b'>"), "&lt;a&amp;&quot;b&apos;&gt;");
    }
}
