//! ffprobe once, keep only the facts the tools need.

use serde::Serialize;
use serde_json::Value;
use std::path::Path;

use crate::ffmpeg::{self, PROBE_TIMEOUT, s};

#[derive(Debug, Clone, Default)]
pub struct MediaInfo {
    pub duration: Option<f64>,
    /// Duration of the first video stream (the edit's frames), when the file states it.
    pub video_duration: Option<f64>,
    pub size_bytes: Option<u64>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub fps: Option<f64>,
    /// `avg_frame_rate` as written, e.g. "25/1" (compared exactly by concat).
    pub fps_raw: Option<String>,
    pub nb_frames: Option<u64>,
    pub vcodec: Option<String>,
    pub pix_fmt: Option<String>,
    pub acodec: Option<String>,
    pub sample_rate: Option<String>,
    pub channels: Option<u64>,
    pub has_video: bool,
    pub has_audio: bool,
    /// Number of streams of any kind.
    pub streams: usize,
    /// Every container and stream tag key, lowercased, with its value.
    pub tags: Vec<(String, String)>,
}

pub async fn probe(path: &Path) -> Result<MediaInfo, String> {
    let args = vec![
        s("-v"),
        s("error"),
        s("-print_format"),
        s("json"),
        s("-show_format"),
        s("-show_streams"),
        path.to_string_lossy().into_owned(),
    ];
    let out = ffmpeg::run("ffprobe", &args, PROBE_TIMEOUT).await?;
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| "ffprobe returned unreadable json".to_owned())?;
    Ok(parse(&v))
}

pub fn parse(v: &Value) -> MediaInfo {
    let mut m = MediaInfo {
        size_bytes: str_num(v.pointer("/format/size")),
        ..MediaInfo::default()
    };
    collect_tags(v.pointer("/format/tags"), &mut m.tags);
    let mut video_duration = None;
    for st in v
        .get("streams")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        m.streams += 1;
        collect_tags(st.get("tags"), &mut m.tags);
        match st.get("codec_type").and_then(Value::as_str) {
            Some("video") if !m.has_video => {
                m.has_video = true;
                m.vcodec = text(st, "codec_name");
                m.pix_fmt = text(st, "pix_fmt");
                m.width = st.get("width").and_then(Value::as_u64);
                m.height = st.get("height").and_then(Value::as_u64);
                m.fps_raw = text(st, "avg_frame_rate");
                m.fps = m.fps_raw.as_deref().and_then(ratio);
                m.nb_frames = str_num(st.get("nb_frames"));
                video_duration = str_num(st.get("duration"));
            }
            Some("audio") if !m.has_audio => {
                m.has_audio = true;
                m.acodec = text(st, "codec_name");
                m.sample_rate = text(st, "sample_rate");
                m.channels = st.get("channels").and_then(Value::as_u64);
            }
            _ => {}
        }
    }
    m.video_duration = video_duration;
    m.duration = str_num(v.pointer("/format/duration")).or(video_duration);
    m
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn str_num<T: std::str::FromStr>(v: Option<&Value>) -> Option<T> {
    v.and_then(Value::as_str).and_then(|s| s.parse().ok())
}

/// "30000/1001" → 29.97; "0/0" → None.
pub fn ratio(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/').unwrap_or((s, "1"));
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d != 0.0 && n > 0.0).then(|| n / d)
}

fn collect_tags(v: Option<&Value>, into: &mut Vec<(String, String)>) {
    if let Some(obj) = v.and_then(Value::as_object) {
        for (k, val) in obj {
            let val = val
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| val.to_string());
            into.push((k.to_lowercase(), val));
        }
    }
}

/// What the `probe` tool returns. Every string is capped, so the answer has a fixed ceiling.
#[derive(Debug, Serialize)]
pub struct ProbeOut {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
}

/// Most bytes of a path echoed back in any answer.
pub const MAX_ECHO_PATH: usize = 120;
const MAX_CODEC: usize = 24;

impl ProbeOut {
    pub fn from_info(display: &str, m: &MediaInfo) -> Self {
        Self {
            path: echo_path(display),
            duration_secs: m.duration.map(round3),
            width: m.width,
            height: m.height,
            fps: m.fps.map(round3),
            video_codec: m
                .vcodec
                .as_deref()
                .map(|c| crate::errors::truncate(c, MAX_CODEC)),
            audio_codec: m
                .acodec
                .as_deref()
                .map(|c| crate::errors::truncate(c, MAX_CODEC)),
            size_bytes: m.size_bytes,
        }
    }
}

/// Paths echoed to the agent keep their end (the file name), cut from the front to at most
/// [`MAX_ECHO_PATH`] bytes, on a character boundary.
pub fn echo_path(p: &str) -> String {
    if p.len() <= MAX_ECHO_PATH {
        return p.to_owned();
    }
    let budget = MAX_ECHO_PATH - '…'.len_utf8();
    let mut start = p.len() - budget;
    while !p.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &p[start..])
}

pub fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
