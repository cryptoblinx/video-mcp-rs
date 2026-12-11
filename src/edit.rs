//! `cut` and `concat`: the two v0.1 edits, now safe to point at real footage.
//! Arguments are checked (`check_*`) before the server creates any output folder.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::ffmpeg::{self, INPUT_FORMATS, TempFile, s, secs};
use crate::probe::{self, MediaInfo, echo_path, round3};

/// Longest clip `cut` will write.
pub const MAX_CLIP_SECS: f64 = 120.0;
/// Most inputs `concat` accepts.
pub const MAX_CONCAT: usize = 12;

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CutMode {
    // Stream copy: fast, starts on the keyframe before `start_secs`, length not exact.
    #[default]
    Copy,
    // Re-encode (H.264 CRF 18 + AAC 192k): frame-accurate start and length.
    Exact,
}

#[derive(Debug, Serialize)]
pub struct EditOut {
    pub output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

pub fn check_cut(start: f64, duration: f64) -> Result<(), String> {
    if !start.is_finite() || !(0.0..86_400.0).contains(&start) {
        return Err("start_secs must be in [0, 86400)".into());
    }
    if !duration.is_finite() || duration <= 0.0 || duration > MAX_CLIP_SECS {
        return Err(format!("duration_secs must be in (0, {MAX_CLIP_SECS}]"));
    }
    Ok(())
}

pub async fn cut(
    input: &Path,
    output: &Path,
    start: f64,
    duration: f64,
    mode: CutMode,
    overwrite: bool,
    display: &str,
) -> Result<EditOut, String> {
    check_cut(start, duration)?;
    let mut args = vec![s("-v"), s("error"), s("-ss"), secs(start)];
    args.extend([
        s("-i"),
        input.to_string_lossy().into_owned(),
        s("-t"),
        secs(duration),
    ]);
    match mode {
        CutMode::Copy => args.extend([s("-c"), s("copy"), s("-avoid_negative_ts"), s("make_zero")]),
        CutMode::Exact => args.extend(
            [
                "-c:v", "libx264", "-crf", "18", "-preset", "medium", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "192k",
            ]
            .map(s),
        ),
    }
    ffmpeg::encode_to(output, args, ffmpeg::edit_timeout(), overwrite).await?;
    finish(output, display).await
}

/// Probe every input and refuse a mismatch, before anything is written.
pub async fn check_concat(inputs: &[PathBuf]) -> Result<(), String> {
    if inputs.len() < 2 || inputs.len() > MAX_CONCAT {
        return Err(format!("concat needs 2..={MAX_CONCAT} inputs"));
    }
    let mut infos = Vec::with_capacity(inputs.len());
    for p in inputs {
        infos.push(probe::probe(p).await?);
    }
    match first_mismatch(&infos) {
        Some(msg) => Err(format!("inputs do not match, re-encode first: {msg}")),
        None => Ok(()),
    }
}

pub async fn concat(
    inputs: &[PathBuf],
    output: &Path,
    overwrite: bool,
    display: &str,
) -> Result<EditOut, String> {
    check_concat(inputs).await?;
    let list = TempFile(ffmpeg::temp_sibling(output, Some("concat.txt")));
    let mut body = String::new();
    for p in inputs {
        let plain = p.to_string_lossy();
        let plain = plain.trim_start_matches(r"\\?\");
        let path = plain.replace('\\', "/").replace('\'', "'\\''");
        body.push_str(&format!("file '{path}'\n"));
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&list.0)
        .and_then(|mut f| f.write_all(body.as_bytes()))
        .map_err(|e| format!("write concat list: {}", e.kind()))?;
    let args = vec![
        s("-v"),
        s("error"),
        s("-f"),
        s("concat"),
        s("-safe"),
        s("0"),
        s("-format_whitelist"),
        format!("concat,{INPUT_FORMATS}"),
        s("-i"),
        list.0.to_string_lossy().into_owned(),
        s("-c"),
        s("copy"),
    ];
    ffmpeg::encode_to(output, args, ffmpeg::edit_timeout(), overwrite).await?;
    drop(list);
    finish(output, display).await
}

/// First field where an input differs from input 1, or None when all match.
pub fn first_mismatch(infos: &[MediaInfo]) -> Option<String> {
    let first = infos.first()?;
    for (i, m) in infos.iter().enumerate().skip(1) {
        let fields: [(&str, String, String); 9] = [
            ("size", dims(first), dims(m)),
            ("fps", opt(&first.fps_raw), opt(&m.fps_raw)),
            ("video codec", opt(&first.vcodec), opt(&m.vcodec)),
            ("pixel format", opt(&first.pix_fmt), opt(&m.pix_fmt)),
            (
                "audio",
                first.has_audio.to_string(),
                m.has_audio.to_string(),
            ),
            ("audio codec", opt(&first.acodec), opt(&m.acodec)),
            ("sample rate", opt(&first.sample_rate), opt(&m.sample_rate)),
            (
                "channels",
                format!("{:?}", first.channels),
                format!("{:?}", m.channels),
            ),
            (
                "stream count",
                first.streams.to_string(),
                m.streams.to_string(),
            ),
        ];
        for (name, a, b) in fields {
            if a != b {
                return Some(format!("input {} {name} {b} vs input 1 {a}", i + 1));
            }
        }
    }
    None
}

fn dims(m: &MediaInfo) -> String {
    format!("{}x{}", m.width.unwrap_or(0), m.height.unwrap_or(0))
}

fn opt(v: &Option<String>) -> String {
    v.clone().unwrap_or_else(|| "none".into())
}

pub async fn finish(output: &Path, display: &str) -> Result<EditOut, String> {
    let m = probe::probe(output).await?;
    Ok(EditOut {
        output: echo_path(display),
        duration_secs: m.duration.map(round3),
        size_bytes: m.size_bytes,
    })
}
