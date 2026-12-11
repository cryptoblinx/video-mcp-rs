//! Run ffmpeg/ffprobe with a time limit, hardened inputs and capped output.
//!
//! - The child is killed when the limit hits or the calling future is dropped (client cancelled).
//! - Every input is opened with `-protocol_whitelist file` and a container whitelist, so a
//!   playlist or concat file planted under the root cannot pull in files from elsewhere.
//! - stdout/stderr are read to at most [`MAX_PIPE_BYTES`].
//! - Encodes are written to a hidden temp file and published at the end, never over an existing
//!   file unless the call asked for `overwrite`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Time limit for ffprobe and single-frame reads.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(60);
/// Default time limit for encodes; `VIDEO_MCP_TIMEOUT_SECS` overrides it (1..=3600).
pub const DEFAULT_EDIT_TIMEOUT_SECS: u64 = 600;
/// Most bytes read from a child's stdout or stderr.
pub const MAX_PIPE_BYTES: u64 = 64 * 1024 * 1024;
/// Containers an input may be opened as. No playlists (hls), no concat lists, no network.
pub const INPUT_FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,image2,png_pipe,jpeg_pipe,webp_pipe,wav,mp3,aac,flac,ogg";
/// Stderr lines kept for an error message (the error is cut to 300 chars later).
const ERR_TAIL_LINES: usize = 3;

pub struct Output {
    pub stdout: Vec<u8>,
    pub stderr: String,
}

pub fn edit_timeout() -> Duration {
    let secs = std::env::var("VIDEO_MCP_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|v| (1..=3600).contains(v))
        .unwrap_or(DEFAULT_EDIT_TIMEOUT_SECS);
    Duration::from_secs(secs)
}

/// Insert the input whitelists before every `-i` (ffmpeg) or at the front (ffprobe),
/// unless the caller already set a `-format_whitelist` for that input.
pub fn harden(cmd: &str, args: &[String]) -> Vec<String> {
    let guard = |out: &mut Vec<String>| {
        out.extend(
            [
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                INPUT_FORMATS,
            ]
            .map(String::from),
        )
    };
    let mut out = Vec::with_capacity(args.len() + 8);
    if cmd == "ffprobe" {
        guard(&mut out);
        out.extend_from_slice(args);
        return out;
    }
    out.push("-nostdin".into());
    for (i, a) in args.iter().enumerate() {
        let preset = i >= 2 && args[i - 2] == "-format_whitelist";
        if a == "-i" && !preset {
            guard(&mut out);
        }
        out.push(a.clone());
    }
    out
}

pub async fn run(cmd: &str, args: &[String], limit: Duration) -> Result<Output, String> {
    let mut command = Command::new(cmd);
    command
        .args(harden(cmd, args))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::tree::prepare(&mut command);
    let mut child = command
        .spawn()
        .map_err(|e| format!("{cmd} failed to start: {}", e.kind()))?;
    // Declared after `child`, so on a dropped future (client cancelled) the whole tree is
    // killed first, then the direct child.
    let mut tree = crate::tree::Tree::attach(&child);
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let status = match tokio::time::timeout(limit, child.wait()).await {
        Ok(r) => {
            tree.disarm();
            r.map_err(|e| format!("{cmd} failed: {}", e.kind()))?
        }
        Err(_) => {
            // Kill the whole tree (the real encoder may be a grandchild behind a launcher), then
            // wait for the direct child, so the output file is released before cleanup.
            tree.kill();
            let _ = child.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(5), stdout).await;
            return Err(format!("{cmd} timed out after {}s", limit.as_secs()));
        }
    };
    let (stdout, out_full) = stdout.await.unwrap_or_default();
    let (stderr, _) = stderr.await.unwrap_or_default();
    let stderr = String::from_utf8_lossy(&stderr).into_owned();
    if !status.success() {
        let tail: Vec<&str> = stderr
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        let start = tail.len().saturating_sub(ERR_TAIL_LINES);
        return Err(format!("{cmd} failed: {}", tail[start..].join(" | ")));
    }
    if out_full {
        return Err(format!(
            "{cmd} output larger than {} MiB",
            MAX_PIPE_BYTES >> 20
        ));
    }
    Ok(Output { stdout, stderr })
}

/// Read a pipe on its own task (a full pipe never blocks the child), keeping at most
/// [`MAX_PIPE_BYTES`] and discarding the rest. Returns (bytes, overflowed).
fn drain<R>(pipe: Option<R>) -> tokio::task::JoinHandle<(Vec<u8>, bool)>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut buf = Vec::new();
        let Some(mut p) = pipe else {
            return (buf, false);
        };
        let _ = (&mut p).take(MAX_PIPE_BYTES).read_to_end(&mut buf).await;
        let mut sink = [0u8; 8192];
        let mut over = false;
        while let Ok(n) = p.read(&mut sink).await {
            if n == 0 {
                break;
            }
            over = true;
        }
        (buf, over)
    })
}

/// An encode sitting in a hidden temp file next to its target, not yet published.
/// Dropping it removes the temp file.
pub struct Staged {
    tmp: TempFile,
    target: PathBuf,
}

impl Staged {
    /// A staged file that already exists on disk (tests, and callers that wrote it themselves).
    pub fn from_parts(tmp: PathBuf, target: PathBuf) -> Self {
        Self {
            tmp: TempFile(tmp),
            target,
        }
    }

    pub fn path(&self) -> &Path {
        &self.tmp.0
    }

    /// Move into place. Without `overwrite` this never replaces a file, even one that
    /// appeared while the encode ran (hard link fails if the target exists).
    pub fn publish(mut self, overwrite: bool) -> Result<(), String> {
        let tmp = std::mem::take(&mut self.tmp.0);
        let placed = if overwrite {
            std::fs::rename(&tmp, &self.target)
        } else {
            std::fs::hard_link(&tmp, &self.target).and_then(|()| std::fs::remove_file(&tmp))
        };
        match placed {
            Ok(()) => Ok(()),
            Err(e) => {
                self.tmp.0 = tmp;
                Err(match e.kind() {
                    std::io::ErrorKind::AlreadyExists => {
                        "output appeared while encoding; pass overwrite: true to replace it".into()
                    }
                    k => format!("could not place output: {k}"),
                })
            }
        }
    }
}

/// Encode to a temp sibling of `target`; publish later with [`Staged::publish`].
pub async fn encode_staged(
    target: &Path,
    mut args: Vec<String>,
    limit: Duration,
) -> Result<Staged, String> {
    let tmp = TempFile(temp_sibling(target, None));
    args.push("-y".into());
    args.push(tmp.0.to_string_lossy().into_owned());
    run("ffmpeg", &args, limit).await?;
    Ok(Staged {
        tmp,
        target: target.to_path_buf(),
    })
}

pub async fn encode_to(
    target: &Path,
    args: Vec<String>,
    limit: Duration,
    overwrite: bool,
) -> Result<(), String> {
    encode_staged(target, args, limit).await?.publish(overwrite)
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Hidden, unique sibling name: `.{stem}.part-{pid}-{n}{ext}` (or `ext_override`).
pub fn temp_sibling(target: &Path, ext_override: Option<&str>) -> PathBuf {
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = match ext_override {
        Some(e) => format!(".{e}"),
        None => target
            .extension()
            .map(|s| format!(".{}", s.to_string_lossy()))
            .unwrap_or_default(),
    };
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    target.with_file_name(format!(".{stem}.part-{}-{n}{ext}", std::process::id()))
}

/// A temp file removed on drop. On Windows a just-killed ffmpeg may hold the handle for a
/// moment, so a failed delete is retried in the background for up to 5 s.
pub struct TempFile(pub PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        if self.0.as_os_str().is_empty()
            || std::fs::remove_file(&self.0).is_ok()
            || !self.0.exists()
        {
            return;
        }
        let p = std::mem::take(&mut self.0);
        std::thread::spawn(move || {
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(100));
                if std::fs::remove_file(&p).is_ok() || !p.exists() {
                    return;
                }
            }
        });
    }
}

/// Seconds as ffmpeg wants them: fixed 3 decimals, no exponent.
pub fn secs(v: f64) -> String {
    format!("{v:.3}")
}

pub fn s(v: impl Into<String>) -> String {
    v.into()
}
