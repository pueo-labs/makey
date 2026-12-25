use crate::error::{MakeyError, MakeyResult};
use std::path::{Component, Path, PathBuf};

/// Strict project-root confinement helper. Ensures all read and write targets
/// resolve strictly beneath `project_root` without escaping via `..`,
/// absolute paths, or symlinks.
#[derive(Debug, Clone)]
pub struct ProjectSandbox {
    root_canonical: PathBuf,
}

impl ProjectSandbox {
    pub fn new(project_root: &Path) -> MakeyResult<Self> {
        if !project_root.exists() {
            return Err(MakeyError::NotFound(format!(
                "project root '{}' does not exist",
                project_root.display()
            )));
        }
        let root_canonical = std::fs::canonicalize(project_root)?;
        Ok(Self { root_canonical })
    }

    pub fn root(&self) -> &Path {
        &self.root_canonical
    }

    pub fn root_display(&self) -> String {
        self.root_canonical.to_string_lossy().into_owned()
    }

    /// Resolves a path strictly inside `project_root`. For non-existent files
    /// (such as output destinations), canonicalizes the deepest existing
    /// ancestor and appends remaining clean relative components.
    pub fn resolve(&self, candidate: &Path) -> MakeyResult<PathBuf> {
        let joined = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.root_canonical.join(candidate)
        };

        let normalized = lexical_normalize(&joined).ok_or_else(|| MakeyError::ScopeViolation {
            path: candidate.display().to_string(),
            root: self.root_display(),
        })?;

        if !normalized.starts_with(&self.root_canonical) {
            return Err(MakeyError::ScopeViolation {
                path: candidate.display().to_string(),
                root: self.root_display(),
            });
        }

        // Canonicalize the deepest existing ancestor to defeat symlink escapes.
        let mut probe = normalized.as_path();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        while !probe.exists() {
            let name = probe
                .file_name()
                .ok_or_else(|| MakeyError::ScopeViolation {
                    path: candidate.display().to_string(),
                    root: self.root_display(),
                })?;
            tail.push(name.to_os_string());
            probe = probe.parent().ok_or_else(|| MakeyError::ScopeViolation {
                path: candidate.display().to_string(),
                root: self.root_display(),
            })?;
        }

        let mut canonical = std::fs::canonicalize(probe)?;
        for seg in tail.into_iter().rev() {
            canonical.push(seg);
        }

        if !canonical.starts_with(&self.root_canonical) {
            return Err(MakeyError::ScopeViolation {
                path: candidate.display().to_string(),
                root: self.root_display(),
            });
        }

        Ok(canonical)
    }

    /// Resolves an existing file inside `project_root`, returning NotFound if missing.
    pub fn resolve_existing(&self, candidate: &Path) -> MakeyResult<PathBuf> {
        let resolved = self.resolve(candidate)?;
        if !resolved.exists() {
            return Err(MakeyError::NotFound(format!(
                "file '{}' not found inside project root",
                candidate.display()
            )));
        }
        Ok(resolved)
    }

    /// Returns a clean forward-slash relative path for deterministic manifests and ZIPs.
    pub fn relative_posix(&self, resolved: &Path) -> MakeyResult<String> {
        let rel = resolved.strip_prefix(&self.root_canonical).map_err(|_| {
            MakeyError::ScopeViolation {
                path: resolved.display().to_string(),
                root: self.root_display(),
            }
        })?;
        let parts: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        Ok(parts.join("/"))
    }
}

fn lexical_normalize(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_parent_traversal() {
        let dir = std::env::temp_dir().join("makey_sandbox_test_traversal");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sb = ProjectSandbox::new(&dir).unwrap();
        let err = sb.resolve(Path::new("../outside.txt")).unwrap_err();
        assert_eq!(err.code(), "SCOPE_VIOLATION");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn allows_nested_new_output_path() {
        let dir = std::env::temp_dir().join("makey_sandbox_test_nested");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sb = ProjectSandbox::new(&dir).unwrap();
        let p = sb.resolve(Path::new("out/bundle/file.zip")).unwrap();
        assert!(p.starts_with(sb.root()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
