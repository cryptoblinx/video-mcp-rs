//! Jail all media paths under VIDEO_MCP_ROOT.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Root {
    root: PathBuf,
}

impl Root {
    pub fn from_env() -> Result<Self, String> {
        let raw = std::env::var("VIDEO_MCP_ROOT").map_err(|_| {
            "VIDEO_MCP_ROOT must be set to an absolute directory agents may read/write".to_owned()
        })?;
        let root = PathBuf::from(raw.trim());
        if !root.is_absolute() {
            return Err("VIDEO_MCP_ROOT must be an absolute path".into());
        }
        if !root.is_dir() {
            return Err(format!("VIDEO_MCP_ROOT is not a directory: {}", root.display()));
        }
        let root = root
            .canonicalize()
            .map_err(|e| format!("VIDEO_MCP_ROOT canonicalize failed: {e}"))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a relative-or-absolute path and ensure it stays under the root.
    pub fn resolve(&self, user: &str) -> Result<PathBuf, String> {
        let user = user.trim();
        if user.is_empty() {
            return Err("path must not be empty".into());
        }
        if user.chars().any(char::is_control) {
            return Err("path must not contain control characters".into());
        }
        let candidate = if Path::new(user).is_absolute() {
            PathBuf::from(user)
        } else {
            self.root.join(user)
        };
        // For outputs that do not exist yet, canonicalize the parent.
        let resolved = if candidate.exists() {
            candidate
                .canonicalize()
                .map_err(|e| format!("path resolve failed: {e}"))?
        } else {
            let parent = candidate.parent().ok_or("path has no parent")?;
            if !parent.exists() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("create parent failed: {e}"))?;
            }
            let parent = parent
                .canonicalize()
                .map_err(|e| format!("parent resolve failed: {e}"))?;
            let name = candidate
                .file_name()
                .ok_or("path has no file name")?;
            parent.join(name)
        };
        if !resolved.starts_with(&self.root) {
            return Err("path escapes VIDEO_MCP_ROOT".into());
        }
        Ok(resolved)
    }

    pub fn rel_display(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.display().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rejects_escape() {
        let tmp = std::env::temp_dir().join(format!("video-mcp-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let root = Root {
            root: tmp.canonicalize().unwrap(),
        };
        assert!(root.resolve("../outside.mp4").is_err());
        let _ = fs::remove_dir_all(root.root());
    }
}
