//! Path jail. Reads anywhere under `VIDEO_MCP_ROOT`; writes only under `VIDEO_MCP_ROOT/out/`.
//!
//! Nothing is created on disk until a path has been checked to stay inside the jail.

use std::path::{Component, Path, PathBuf};

/// Name of the only folder tools may write into, relative to the root.
pub const OUT_DIR: &str = "out";
/// Longest path string accepted from the agent.
pub const MAX_PATH_CHARS: usize = 512;
/// Video outputs `cut`, `concat` and `master_export` may write.
pub const VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm"];
/// Image outputs `contact_sheet` may write.
pub const PNG_EXTS: &[&str] = &["png"];
/// `master_export` may also write an audio-only `.m4a` (voices before mixing).
pub const MASTER_EXTS: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm", "m4a"];

#[derive(Clone, Debug)]
pub struct Root {
    root: PathBuf,
}

impl Root {
    pub fn from_env() -> Result<Self, String> {
        let raw = std::env::var("VIDEO_MCP_ROOT")
            .map_err(|_| "VIDEO_MCP_ROOT must be set to an absolute directory".to_owned())?;
        Self::new(Path::new(raw.trim()))
    }

    pub fn new(dir: &Path) -> Result<Self, String> {
        if !dir.is_absolute() {
            return Err("VIDEO_MCP_ROOT must be an absolute path".into());
        }
        if !dir.is_dir() {
            return Err("VIDEO_MCP_ROOT is not a directory".into());
        }
        let root = dir
            .canonicalize()
            .map_err(|e| format!("VIDEO_MCP_ROOT canonicalize failed: {e}"))?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// An existing file inside the root. Never creates anything.
    /// The path is checked as text first, so a UNC or device path is never even opened.
    pub fn resolve_read(&self, user: &str) -> Result<PathBuf, String> {
        let user = check_text(user)?;
        let norm = user.replace('\\', "/");
        if norm.starts_with("//") || norm.contains("/?/") {
            return Err("network and device paths are not allowed".into());
        }
        let p = Path::new(user);
        let candidate = if p.is_absolute() {
            if !lexically_inside(&norm, &self.root) {
                return Err("path escapes VIDEO_MCP_ROOT".into());
            }
            PathBuf::from(user)
        } else {
            if p.components()
                .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
            {
                return Err("path must be relative to the root or absolute inside it".into());
            }
            self.root.join(user)
        };
        let resolved = candidate
            .canonicalize()
            .map_err(|_| "input not found".to_owned())?;
        if !resolved.starts_with(&self.root) {
            return Err("path escapes VIDEO_MCP_ROOT".into());
        }
        if !resolved.is_file() {
            return Err("input is not a file".into());
        }
        Ok(resolved)
    }

    /// A new file under `root/out/`. `user` is relative to `out/` (a leading `out/` is accepted).
    /// Refuses absolute paths, `..`, and an existing file unless `overwrite`.
    /// Parent folders are created one level at a time, each checked to stay inside `out/`.
    /// `exts` lists the allowed extensions (lowercase, no dot).
    pub fn resolve_write(
        &self,
        user: &str,
        overwrite: bool,
        exts: &[&str],
    ) -> Result<PathBuf, String> {
        let user = check_text(user)?;
        if user.contains('%') {
            return Err("output must not contain % (ffmpeg would write numbered files)".into());
        }
        let ext = Path::new(user)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !exts.contains(&ext.as_str()) {
            return Err(format!(
                "output extension must be one of: {}",
                exts.join(", ")
            ));
        }
        let rel = Path::new(user);
        if rel.is_absolute() || rel.has_root() {
            return Err("output must be relative to out/".into());
        }
        let mut parts: Vec<&std::ffi::OsStr> = Vec::new();
        for c in rel.components() {
            match c {
                Component::Normal(p) => {
                    let t = p.to_string_lossy();
                    if t.ends_with('.') || t.ends_with(' ') || t.contains(':') {
                        return Err(
                            "output name parts must not end in . or space, or contain :".into()
                        );
                    }
                    parts.push(p)
                }
                Component::CurDir => {}
                _ => return Err("output must not contain .. or a drive prefix".into()),
            }
        }
        if parts
            .first()
            .is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(OUT_DIR))
        {
            parts.remove(0);
        }
        let Some((name, dirs)) = parts.split_last() else {
            return Err("output needs a file name".into());
        };
        let out = self.out_dir()?;
        let mut dir = out.clone();
        for d in dirs {
            let next = dir.join(d);
            create_dir_once(&next, "create folder failed")?;
            let canon = next
                .canonicalize()
                .map_err(|_| "folder resolve failed".to_owned())?;
            if !canon.starts_with(&out) || !canon.is_dir() {
                return Err("output escapes out/".into());
            }
            dir = canon;
        }
        let target = dir.join(name);
        if target.exists() {
            let canon = target
                .canonicalize()
                .map_err(|_| "output resolve failed".to_owned())?;
            if !canon.starts_with(&out) {
                return Err("output escapes out/".into());
            }
            if !overwrite {
                return Err("output exists; pass overwrite: true to replace it".into());
            }
            if !canon.is_file() {
                return Err("output exists and is not a file".into());
            }
        }
        Ok(target)
    }

    /// `root/out`, created on first use. Refuses an `out` that is a link pointing elsewhere.
    pub fn out_dir(&self) -> Result<PathBuf, String> {
        let out = self.root.join(OUT_DIR);
        create_dir_once(&out, "create out/ failed")?;
        let canon = out
            .canonicalize()
            .map_err(|_| "out/ resolve failed".to_owned())?;
        if canon != out || !canon.is_dir() {
            return Err("out/ must be a real folder, not a link".into());
        }
        Ok(canon)
    }

    /// Path shown to the agent: relative to the root, forward slashes, never absolute.
    pub fn rel_display(&self, path: &Path) -> String {
        match path.strip_prefix(&self.root) {
            Ok(p) => p.to_string_lossy().replace('\\', "/"),
            Err(_) => path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    /// Error text for the agent: root replaced, capped at [`crate::errors::MAX_ERROR_CHARS`].
    pub fn clean_error(&self, msg: &str) -> String {
        crate::errors::clean(msg, &self.root)
    }
}

/// Text-only check that an absolute path starts with the root (case-insensitive on Windows).
fn lexically_inside(norm_user: &str, root: &Path) -> bool {
    let root = root.to_string_lossy();
    let root = root.trim_start_matches(r"\\?\").replace('\\', "/");
    let root = root.trim_end_matches('/');
    let (u, r) = if cfg!(windows) {
        (norm_user.to_lowercase(), root.to_lowercase())
    } else {
        (norm_user.to_owned(), root.to_owned())
    };
    u == r || u.starts_with(&format!("{r}/"))
}

/// Create one folder; another call creating it at the same moment is fine.
fn create_dir_once(dir: &Path, what: &str) -> Result<(), String> {
    match std::fs::create_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(format!("{what}: {}", e.kind())),
    }
}

fn check_text(user: &str) -> Result<&str, String> {
    let user = user.trim();
    if user.is_empty() {
        return Err("path must not be empty".into());
    }
    if user.chars().count() > MAX_PATH_CHARS {
        return Err(format!("path longer than {MAX_PATH_CHARS} characters"));
    }
    if user.chars().any(char::is_control) {
        return Err("path must not contain control characters".into());
    }
    Ok(user)
}
