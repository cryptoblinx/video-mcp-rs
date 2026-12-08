//! Thin ffmpeg/ffprobe wrappers with hard caps.

use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use tokio::process::Command;

/// Max seconds a single cut or title card may produce.
pub const MAX_CLIP_SECS: f64 = 120.0;
/// Max inputs to concat.
pub const MAX_CONCAT: usize = 12;
/// Max characters of probe JSON returned to the model.
pub const MAX_PROBE_CHARS: usize = 2_000;

#[derive(Debug, Clone, Serialize)]
pub struct ProbeOut {
    pub path: String,
    pub duration_secs: Option<f64>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub size_bytes: Option<u64>,
    /// Approx UTF-8 length of this JSON object (metric: context diet).
    pub result_chars: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EditOut {
    pub output: String,
    pub duration_secs: Option<f64>,
    pub size_bytes: Option<u64>,
    pub result_chars: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

async fn run(cmd: &str, args: &[&str]) -> Result<(String, String), String> {
    let out = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("{cmd} failed to start: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        let err = stderr.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
        return Err(format!("{cmd} exited nonzero: {err}"));
    }
    Ok((stdout, stderr))
}

fn file_size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

pub async fn probe(path: &Path, display: &str) -> Result<ProbeOut, String> {
    let path_s = path.to_string_lossy();
    let (stdout, _) = run(
        "ffprobe",
        &[
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            path_s.as_ref(),
        ],
    )
    .await?;
    let v: Value = serde_json::from_str(&stdout).map_err(|e| format!("ffprobe json: {e}"))?;
    let duration_secs = v
        .pointer("/format/duration")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok());
    let size_bytes = v
        .pointer("/format/size")
        .and_then(Value::as_str)
        .and_then(|s| s.parse().ok())
        .or_else(|| file_size(path));

    let mut width = None;
    let mut height = None;
    let mut video_codec = None;
    let mut audio_codec = None;
    if let Some(streams) = v.get("streams").and_then(Value::as_array) {
        for s in streams {
            match s.get("codec_type").and_then(Value::as_str) {
                Some("video") if video_codec.is_none() => {
                    video_codec = s.get("codec_name").and_then(Value::as_str).map(str::to_owned);
                    width = s.get("width").and_then(Value::as_u64);
                    height = s.get("height").and_then(Value::as_u64);
                }
                Some("audio") if audio_codec.is_none() => {
                    audio_codec = s.get("codec_name").and_then(Value::as_str).map(str::to_owned);
                }
                _ => {}
            }
        }
    }

    let mut out = ProbeOut {
        path: display.to_owned(),
        duration_secs,
        width,
        height,
        video_codec,
        audio_codec,
        size_bytes,
        result_chars: 0,
        note: Some("compact probe only — not full ffprobe dump".into()),
    };
    out.result_chars = serde_json::to_string(&out).map(|s| s.len()).unwrap_or(0);
    if out.result_chars > MAX_PROBE_CHARS {
        out.note = Some(format!(
            "probe trimmed conceptually under {MAX_PROBE_CHARS} chars (metric: context diet)"
        ));
    }
    Ok(out)
}

pub async fn cut(
    input: &Path,
    output: &Path,
    start_secs: f64,
    duration_secs: f64,
    display_out: &str,
) -> Result<EditOut, String> {
    if !(0.0..86_400.0).contains(&start_secs) {
        return Err("start_secs out of range".into());
    }
    if duration_secs <= 0.0 || duration_secs > MAX_CLIP_SECS {
        return Err(format!("duration_secs must be in (0, {MAX_CLIP_SECS}]"));
    }
    let inn = input.to_string_lossy();
    let outp = output.to_string_lossy();
    let start = format!("{start_secs}");
    let dur = format!("{duration_secs}");
    run(
        "ffmpeg",
        &[
            "-y",
            "-ss",
            &start,
            "-i",
            inn.as_ref(),
            "-t",
            &dur,
            "-c",
            "copy",
            outp.as_ref(),
        ],
    )
    .await?;
    finish_edit(output, display_out, "cut stream-copy when possible").await
}

pub async fn concat(
    inputs: &[PathBuf],
    output: &Path,
    display_out: &str,
) -> Result<EditOut, String> {
    if inputs.is_empty() || inputs.len() > MAX_CONCAT {
        return Err(format!("concat needs 1..={MAX_CONCAT} inputs"));
    }
    let list_path = output.with_extension("concat.txt");
    let mut body = String::new();
    for p in inputs {
        let s = p.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
        body.push_str(&format!("file '{s}'\n"));
    }
    std::fs::write(&list_path, body).map_err(|e| format!("write concat list: {e}"))?;
    let list_s = list_path.to_string_lossy();
    let outp = output.to_string_lossy();
    let result = run(
        "ffmpeg",
        &[
            "-y",
            "-f",
            "concat",
            "-safe",
            "0",
            "-i",
            list_s.as_ref(),
            "-c",
            "copy",
            outp.as_ref(),
        ],
    )
    .await;
    let _ = std::fs::remove_file(&list_path);
    result?;
    finish_edit(output, display_out, "concat demuxer stream-copy").await
}

pub async fn title_card(
    output: &Path,
    line1: &str,
    line2: &str,
    duration_secs: f64,
    display_out: &str,
) -> Result<EditOut, String> {
    if duration_secs <= 0.0 || duration_secs > MAX_CLIP_SECS {
        return Err(format!("duration_secs must be in (0, {MAX_CLIP_SECS}]"));
    }
    let l1 = sanitize_drawtext(line1, 80)?;
    let l2 = sanitize_drawtext(line2, 120)?;
    let outp = output.to_string_lossy();
    let dur = format!("{duration_secs}");
    let font = windows_font_opt();
    let font_opt = font
        .as_ref()
        .map(|p| {
            let p = p.replace('\\', "/").replacen(':', "\\:", 1);
            format!(":fontfile='{p}'")
        })
        .unwrap_or_default();
    let vf = format!(
        "drawtext=text='{l1}'{font_opt}:fontsize=48:fontcolor=white:x=(w-text_w)/2:y=(h-text_h)/2-40,\
drawtext=text='{l2}'{font_opt}:fontsize=28:fontcolor=0xaaaaaa:x=(w-text_w)/2:y=(h-text_h)/2+20"
    );
    let color = format!("color=c=0x0b1220:s=1280x720:d={dur}");
    run(
        "ffmpeg",
        &[
            "-y",
            "-f",
            "lavfi",
            "-i",
            &color,
            "-vf",
            &vf,
            "-t",
            &dur,
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            outp.as_ref(),
        ],
    )
    .await?;
    finish_edit(
        output,
        display_out,
        "title_card: problem line + metric line on 1280x720",
    )
    .await
}

fn windows_font_opt() -> Option<String> {
    let candidates = [
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\calibri.ttf",
    ];
    candidates
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .map(str::to_owned)
}

fn sanitize_drawtext(s: &str, max: usize) -> Result<String, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err("text must not be empty".into());
    }
    if t.chars().count() > max {
        return Err(format!("text longer than {max} characters"));
    }
    if t.chars().any(|c| c == '\'' || c == ':' || c == '\\' || c.is_control()) {
        return Err("text must not contain quotes, colons, backslashes, or controls".into());
    }
    Ok(t.to_owned())
}

async fn finish_edit(output: &Path, display_out: &str, note: &str) -> Result<EditOut, String> {
    let probed = probe(output, display_out).await?;
    let mut out = EditOut {
        output: display_out.to_owned(),
        duration_secs: probed.duration_secs,
        size_bytes: probed.size_bytes.or_else(|| file_size(output)),
        result_chars: 0,
        note: Some(note.to_owned()),
    };
    out.result_chars = serde_json::to_string(&out).map(|s| s.len()).unwrap_or(0);
    Ok(out)
}

use std::path::PathBuf;
