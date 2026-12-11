//! `spec_check`: port of system-stacker-videos `bin/content-factory/qc_gate.py` + `media_meta.py`.
//!
//! Same checks, same thresholds: probe, aspect, duration bounds, fps, audio track, the 9:16
//! safe zone (busy graphics in the top 19.3 % or bottom 22.2 % → warn), and generator
//! prompt/workflow text hidden in tags, PNG text chunks or the file bytes (→ fail).
//! The `reel-9x16` profile adds the delivery checks of the HeyGen recipe:
//! 1080x1920, H.264 + AAC, and duration within ±0.05 s of a reference file.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::ffmpeg::{self, PROBE_TIMEOUT, s};
use crate::probe::{self, MediaInfo, echo_path, round3};

pub const SAFE_ZONE_TOP: f64 = 0.193;
pub const SAFE_ZONE_BOTTOM: f64 = 0.778;
const BAND_ENERGY_RATIO: f64 = 1.5;
const MIN_BAND_ENERGY: f64 = 1.5;
const ANALYSIS_HEIGHT: usize = 480;
const ASPECT_TOLERANCE: f64 = 0.01;
const BYTE_SCAN_WINDOW: u64 = 4 * 1024 * 1024;
const REFERENCE_TOLERANCE: f64 = 0.05;
pub const GENERATOR_NEEDLES: [&[u8]; 5] = [
    b"\"class_type\"",
    b"\"workflow\"",
    b"\"prompt\"",
    b"ComfyUI",
    b"\"nodes\"",
];
pub const GENERATOR_TAG_KEYS: [&str; 3] = ["prompt", "workflow", "parameters"];
const IMAGE_EXT: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const VIDEO_EXT: [&str; 4] = ["mp4", "mov", "webm", "mkv"];
/// Hard ceiling of one `spec_check` answer, in bytes.
pub const MAX_ANSWER_BYTES: usize = 600;
const MAX_DETAIL: usize = 90;
/// Most bytes of a PNG parsed for text chunks.
const MAX_PNG_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema, PartialEq, Eq)]
pub enum Profile {
    // qc_gate checks + delivery: 1080x1920, H.264 + AAC.
    #[default]
    #[serde(rename = "reel-9x16")]
    Reel9x16,
    // qc_gate checks only (aspect from `aspect`, default 9:16).
    #[serde(rename = "basic")]
    Basic,
}

#[derive(Debug, Deserialize, JsonSchema, Default)]
pub struct SpecArgs {
    pub path: String,
    /// reel-9x16 adds 1080x1920, h264, aac.
    #[serde(default)]
    pub profile: Profile,
    pub aspect: Option<String>,
    pub min_secs: Option<f64>,
    pub max_secs: Option<f64>,
    pub fps: Option<f64>,
    pub require_audio: Option<bool>,
    pub safe_zone: Option<bool>,
    /// Same video length within 0.05 s.
    pub reference: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub check: &'static str,
    pub verdict: Verdict,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct SpecOut {
    pub path: String,
    pub verdict: Verdict,
    pub passed: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    /// Only checks that did not pass.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<Check>,
    /// Issues dropped to keep the answer under 600 bytes.
    #[serde(skip_serializing_if = "is_zero")]
    pub more: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

pub struct Options {
    pub profile: Profile,
    pub aspect: (u32, u32),
    pub min_secs: Option<f64>,
    pub max_secs: Option<f64>,
    pub fps: Option<f64>,
    pub require_audio: bool,
    pub safe_zone: bool,
    pub reference_duration: Option<f64>,
}

pub fn parse_aspect(a: Option<&str>) -> Result<(u32, u32), String> {
    let Some(a) = a else { return Ok((9, 16)) };
    let (w, h) = a.split_once(':').ok_or("aspect must look like 9:16")?;
    let (w, h): (u32, u32) = (
        w.trim().parse().map_err(|_| "aspect must look like 9:16")?,
        h.trim().parse().map_err(|_| "aspect must look like 9:16")?,
    );
    if w == 0 || h == 0 || w > 100 || h > 100 {
        return Err("aspect numbers must be 1..=100".into());
    }
    Ok((w, h))
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Video,
    Image,
    Other,
}

fn kind(path: &Path) -> Kind {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if VIDEO_EXT.contains(&ext.as_str()) {
        Kind::Video
    } else if IMAGE_EXT.contains(&ext.as_str()) {
        Kind::Image
    } else {
        Kind::Other
    }
}

/// Run every check. Returns the probe facts (if readable) and the checks in order.
pub async fn run_checks(path: &Path, o: &Options) -> (Option<MediaInfo>, Vec<Check>) {
    let mut checks = Vec::new();
    let k = kind(path);
    let info = match probe::probe(path).await {
        Ok(m) if m.has_video => m,
        _ => {
            checks.push(fail("probe", "ffprobe could not read a video stream"));
            return (None, checks);
        }
    };
    checks.push(pass("probe", ""));
    checks.push(check_aspect(&info, o.aspect));
    if o.profile == Profile::Reel9x16 {
        checks.extend(delivery_checks(&info, k));
    }
    if k == Kind::Video {
        if o.min_secs.is_some() || o.max_secs.is_some() {
            checks.push(check_duration(info.duration, o.min_secs, o.max_secs));
        }
        if let Some(r) = o.reference_duration {
            // Video against video: the edit must not drop or add frames. (A master's audio may
            // run up to 0.1 s past the video: loudnorm pads to 100 ms blocks.)
            checks.push(check_reference(info.video_duration.or(info.duration), r));
        }
        if let Some(want) = o.fps {
            let ok = info.fps.is_some_and(|f| (f - want).abs() < 0.01);
            let detail = format!(
                "{} vs expected {want}",
                info.fps
                    .map(round3)
                    .map_or("none".into(), |f| f.to_string())
            );
            checks.push(Check {
                check: "fps",
                verdict: if ok { Verdict::Pass } else { Verdict::Warn },
                detail,
            });
        }
        if o.require_audio {
            checks.push(if info.has_audio {
                pass("audio", "")
            } else {
                fail("audio", "no audio stream")
            });
        }
    }
    if o.safe_zone {
        checks.push(check_safe_zone(path, k, info.duration).await);
    }
    checks.push(check_metadata(path, &info));
    (Some(info), checks)
}

pub fn summarize(display: &str, info: Option<&MediaInfo>, checks: Vec<Check>) -> SpecOut {
    let verdict = checks
        .iter()
        .map(|c| c.verdict)
        .max()
        .unwrap_or(Verdict::Fail);
    let passed = checks.iter().filter(|c| c.verdict == Verdict::Pass).count();
    let mut issues: Vec<Check> = checks
        .into_iter()
        .filter(|c| c.verdict != Verdict::Pass)
        .map(|mut c| {
            c.detail = crate::errors::truncate(&c.detail, MAX_DETAIL);
            c
        })
        .collect();
    // Fails first, so the 600-byte cap drops warnings before it drops a failure.
    issues.sort_by_key(|c| std::cmp::Reverse(c.verdict));
    let mut out = SpecOut {
        path: echo_path(display),
        verdict,
        passed,
        size: info.and_then(|m| Some(format!("{}x{}", m.width?, m.height?))),
        fps: info.and_then(|m| m.fps).map(round3),
        duration_secs: info.and_then(|m| m.duration).map(round3),
        issues,
        more: 0,
    };
    while serde_json::to_string(&out).map_or(0, |j| j.len()) > MAX_ANSWER_BYTES
        && !out.issues.is_empty()
    {
        out.issues.pop();
        out.more += 1;
    }
    out
}

fn pass(check: &'static str, detail: &str) -> Check {
    Check {
        check,
        verdict: Verdict::Pass,
        detail: detail.into(),
    }
}

fn fail(check: &'static str, detail: &str) -> Check {
    Check {
        check,
        verdict: Verdict::Fail,
        detail: detail.into(),
    }
}

fn check_aspect(m: &MediaInfo, (ew, eh): (u32, u32)) -> Check {
    let (Some(w), Some(h)) = (m.width.filter(|w| *w > 0), m.height.filter(|h| *h > 0)) else {
        return fail("aspect", "no dimensions");
    };
    let (actual, wanted) = (w as f64 / h as f64, ew as f64 / eh as f64);
    if (actual - wanted).abs() / wanted <= ASPECT_TOLERANCE {
        pass("aspect", &format!("{w}x{h}"))
    } else {
        fail(
            "aspect",
            &format!("{w}x{h} is {actual:.3}, expected {ew}:{eh} ({wanted:.3})"),
        )
    }
}

fn delivery_checks(m: &MediaInfo, k: Kind) -> Vec<Check> {
    let mut v = Vec::new();
    let size = format!("{}x{}", m.width.unwrap_or(0), m.height.unwrap_or(0));
    v.push(if size == "1080x1920" {
        pass("size", &size)
    } else {
        fail("size", &format!("{size}, expected 1080x1920"))
    });
    if k == Kind::Video {
        let vc = m.vcodec.clone().unwrap_or_default();
        v.push(if vc == "h264" {
            pass("video_codec", &vc)
        } else {
            fail("video_codec", &format!("{vc}, expected h264"))
        });
        if m.has_audio {
            let ac = m.acodec.clone().unwrap_or_default();
            v.push(if ac == "aac" {
                pass("audio_codec", &ac)
            } else {
                fail("audio_codec", &format!("{ac}, expected aac"))
            });
        }
    }
    v
}

fn check_duration(d: Option<f64>, min: Option<f64>, max: Option<f64>) -> Check {
    let Some(d) = d else {
        return fail("duration", "unknown duration");
    };
    if let Some(min) = min.filter(|m| d < *m) {
        return fail("duration", &format!("{d:.2}s is under the {min}s minimum"));
    }
    if let Some(max) = max.filter(|m| d > *m) {
        return fail("duration", &format!("{d:.2}s is over the {max}s maximum"));
    }
    pass("duration", &format!("{d:.2}s"))
}

fn check_reference(d: Option<f64>, reference: f64) -> Check {
    let Some(d) = d else {
        return fail("reference", "unknown duration");
    };
    let diff = d - reference;
    if diff.abs() <= REFERENCE_TOLERANCE {
        pass("reference", &format!("{diff:+.3}s"))
    } else {
        fail(
            "reference",
            &format!("{d:.3}s vs reference {reference:.3}s ({diff:+.3}s)"),
        )
    }
}

/// Same sample points as qc_gate: 0, 25 %, 50 %, 75 % and 0.1 s before the end.
pub fn sample_times(duration: Option<f64>) -> Vec<f64> {
    let Some(d) = duration.filter(|d| *d > 0.0) else {
        return vec![0.0];
    };
    let mut t = vec![0.0, d * 0.25, d * 0.5, d * 0.75, (d - 0.1).max(0.0)];
    t.sort_by(f64::total_cmp);
    t.dedup();
    t
}

async fn grey_frame(path: &Path, t: f64) -> Option<(Vec<u8>, usize)> {
    let args = vec![
        s("-v"),
        s("error"),
        s("-ss"),
        format!("{t:.3}"),
        s("-i"),
        path.to_string_lossy().into_owned(),
        s("-frames:v"),
        s("1"),
        s("-vf"),
        format!("scale=-2:{ANALYSIS_HEIGHT}"),
        s("-f"),
        s("rawvideo"),
        s("-pix_fmt"),
        s("gray"),
        s("-"),
    ];
    let out = ffmpeg::run("ffmpeg", &args, PROBE_TIMEOUT).await.ok()?;
    let data = out.stdout;
    if data.is_empty() || data.len() % ANALYSIS_HEIGHT != 0 {
        return None;
    }
    let w = data.len() / ANALYSIS_HEIGHT;
    Some((data, w))
}

fn band_energy(frame: &[u8], width: usize, rows: std::ops::Range<usize>) -> f64 {
    let (mut total, mut count) = (0u64, 0u64);
    for y in rows {
        let row = &frame[y * width..(y + 1) * width];
        total += row
            .windows(2)
            .map(|p| p[0].abs_diff(p[1]) as u64)
            .sum::<u64>();
        count += width.saturating_sub(1) as u64;
    }
    if count == 0 {
        0.0
    } else {
        total as f64 / count as f64
    }
}

/// (top, middle, bottom) mean horizontal gradient, as in qc_gate `band_energies`.
pub fn band_energies(frame: &[u8], width: usize, height: usize) -> (f64, f64, f64) {
    let top_end = (height as f64 * SAFE_ZONE_TOP) as usize;
    let bottom_start = (height as f64 * SAFE_ZONE_BOTTOM) as usize;
    (
        band_energy(frame, width, 0..top_end),
        band_energy(frame, width, top_end..bottom_start),
        band_energy(frame, width, bottom_start..height),
    )
}

async fn check_safe_zone(path: &Path, k: Kind, duration: Option<f64>) -> Check {
    let times = if k == Kind::Video {
        sample_times(duration)
    } else {
        vec![0.0]
    };
    let mut suspects = Vec::new();
    for &t in &times {
        let Some((frame, w)) = grey_frame(path, t).await else {
            return Check {
                check: "safe_zone",
                verdict: Verdict::Warn,
                detail: format!("could not read a frame at {t:.2}s"),
            };
        };
        let (top, mid, bottom) = band_energies(&frame, w, ANALYSIS_HEIGHT);
        for (band, e) in [("top", top), ("bottom", bottom)] {
            if e > MIN_BAND_ENERGY && e > BAND_ENERGY_RATIO * mid {
                suspects.push(format!("{band} at {t:.2}s ({e:.1} vs {mid:.1})"));
            }
        }
    }
    if suspects.is_empty() {
        pass("safe_zone", &format!("{} frame(s) sampled", times.len()))
    } else {
        Check {
            check: "safe_zone",
            verdict: Verdict::Warn,
            detail: format!("busier than the middle: {}", suspects.join("; ")),
        }
    }
}

pub fn is_generator_text(key: &str, value: &[u8]) -> bool {
    GENERATOR_TAG_KEYS.contains(&key.to_lowercase().as_str())
        || GENERATOR_NEEDLES.iter().any(|n| contains(value, n))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

fn check_metadata(path: &Path, info: &MediaInfo) -> Check {
    let mut hits: Vec<String> = info
        .tags
        .iter()
        .filter(|(k, v)| is_generator_text(k, v.as_bytes()))
        .map(|(k, _)| format!("tag {k}"))
        .collect();
    // PNG by its signature, not its name: a PNG renamed .jpg is still parsed chunk by chunk.
    let is_png = std::fs::File::open(path)
        .and_then(|mut f| {
            let mut sig = [0u8; 8];
            f.read_exact(&mut sig).map(|()| sig)
        })
        .is_ok_and(|sig| sig == PNG_SIGNATURE);
    match if is_png {
        png_hits(path)
    } else {
        byte_scan_hits(path)
    } {
        Ok(h) => hits.extend(h),
        Err(e) => return fail("metadata_clean", &format!("could not read file: {e}")),
    }
    hits.sort();
    hits.dedup();
    if hits.is_empty() {
        pass("metadata_clean", "")
    } else {
        fail("metadata_clean", &hits.join("; "))
    }
}

fn byte_scan_hits(path: &Path) -> Result<Vec<String>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.kind().to_string())?;
    let size = f.metadata().map_err(|e| e.kind().to_string())?.len();
    let mut head = Vec::new();
    (&mut f)
        .take(BYTE_SCAN_WINDOW)
        .read_to_end(&mut head)
        .map_err(|e| e.kind().to_string())?;
    let mut tail = Vec::new();
    if size > BYTE_SCAN_WINDOW {
        f.seek(SeekFrom::Start(
            BYTE_SCAN_WINDOW.max(size - BYTE_SCAN_WINDOW),
        ))
        .map_err(|e| e.kind().to_string())?;
        f.take(BYTE_SCAN_WINDOW)
            .read_to_end(&mut tail)
            .map_err(|e| e.kind().to_string())?;
    }
    let mut found: Vec<String> = GENERATOR_NEEDLES
        .iter()
        .filter(|n| contains(&head, n) || contains(&tail, n))
        .map(|n| format!("bytes contain {}", String::from_utf8_lossy(n)))
        .collect();
    found.sort();
    Ok(found)
}

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// (keyword, value) of every tEXt / zTXt / iTXt chunk; empty for a non-PNG.
pub fn png_text_chunks(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    if !data.starts_with(PNG_SIGNATURE) {
        return out;
    }
    let mut pos = PNG_SIGNATURE.len();
    while pos + 8 <= data.len() {
        let len =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize;
        let kind = &data[pos + 4..pos + 8];
        let Some(end) = pos.checked_add(12).and_then(|p| p.checked_add(len)) else {
            break;
        };
        if end > data.len() {
            break;
        }
        let body = &data[pos + 8..pos + 8 + len];
        if matches!(kind, b"tEXt" | b"zTXt" | b"iTXt") {
            let split = body.iter().position(|b| *b == 0).unwrap_or(body.len());
            let keyword = String::from_utf8_lossy(&body[..split]).into_owned();
            let rest = body.get(split + 1..).unwrap_or_default();
            let value = match kind {
                b"zTXt" if rest.len() > 1 => inflate(&rest[1..]).unwrap_or_else(|| rest.to_vec()),
                b"iTXt" => itxt_text(rest),
                _ => rest.to_vec(),
            };
            out.push((keyword, value));
        }
        pos = end;
        if kind == b"IEND" {
            break;
        }
    }
    out
}

/// iTXt after the keyword: flag, method, language\0, translated keyword\0, text (zlib if flag).
fn itxt_text(rest: &[u8]) -> Vec<u8> {
    let (Some(&flag), Some(tail)) = (rest.first(), rest.get(2..)) else {
        return rest.to_vec();
    };
    let mut parts = tail.splitn(3, |b| *b == 0);
    let (_lang, _translated) = (parts.next(), parts.next());
    let text = parts.next().unwrap_or_default();
    if flag == 1 {
        inflate(text).unwrap_or_else(|| text.to_vec())
    } else {
        text.to_vec()
    }
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .take(16 * 1024 * 1024)
        .read_to_end(&mut out)
        .ok()?;
    Some(out)
}

fn png_hits(path: &Path) -> Result<Vec<String>, String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_PNG_BYTES).read_to_end(&mut data))
        .map_err(|e| e.kind().to_string())?;
    Ok(png_text_chunks(&data)
        .into_iter()
        .filter(|(k, v)| is_generator_text(k, v))
        .map(|(k, _)| format!("png text chunk {k}"))
        .collect())
}
