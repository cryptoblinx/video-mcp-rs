//! `loudness` (EBU R128 read) and `master_export` (final master: loudnorm + clean metadata).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::ffmpeg::{self, PROBE_TIMEOUT, s};
use crate::probe::{self, echo_path, round1};

/// Tags a muxer writes on its own; anything else left after a master is reported.
const MUXER_TAGS: [&str; 7] = [
    "major_brand",
    "minor_version",
    "compatible_brands",
    "handler_name",
    "vendor_id",
    "language",
    "encoder",
];
pub const MAX_LABEL_CHARS: usize = 120;

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Loudness {
    /// Integrated loudness, LUFS.
    pub i_lufs: f64,
    /// True peak, dBTP.
    pub tp_dbtp: f64,
    /// Loudness range, LU.
    pub lra_lu: f64,
}

#[derive(Debug, Serialize)]
pub struct LoudnessOut {
    pub path: String,
    #[serde(flatten)]
    pub loudness: Loudness,
}

/// Measure with the same filter the office scripts use: `ebur128=peak=true`.
pub async fn measure(path: &Path) -> Result<Loudness, String> {
    if !probe::probe(path).await?.has_audio {
        return Err("input has no audio stream".into());
    }
    let args = ["-hide_banner", "-nostats", "-i"]
        .map(s)
        .into_iter()
        .chain([
            path.to_string_lossy().into_owned(),
            s("-map"),
            s("0:a:0"),
            s("-af"),
            s("ebur128=peak=true:framelog=quiet"),
            s("-f"),
            s("null"),
            s("-"),
        ])
        .collect::<Vec<_>>();
    let limit = ffmpeg::edit_timeout().max(PROBE_TIMEOUT);
    let out = ffmpeg::run("ffmpeg", &args, limit).await?;
    let l = parse_summary(&out.stderr).ok_or("no loudness summary")?;
    if !l.i_lufs.is_finite() {
        return Err("audio is silent (integrated loudness is -inf)".into());
    }
    Ok(l)
}

/// Read I, LRA and true Peak from the last ebur128 `Summary:` block.
pub fn parse_summary(stderr: &str) -> Option<Loudness> {
    let summary = &stderr[stderr.rfind("Summary:")?..];
    let field = |key: &str| -> Option<f64> {
        summary
            .lines()
            .map(str::trim)
            .find_map(|l| l.strip_prefix(key))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|n| n.parse().ok())
    };
    Some(Loudness {
        i_lufs: field("I:")?,
        tp_dbtp: field("Peak:")?,
        lra_lu: field("LRA:")?,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MasterArgs {
    pub input: String,
    pub output: String,
    /// From the recipe; final reels -14.
    pub target_lufs: f64,
    /// dBTP, default -1.5.
    pub true_peak: Option<f64>,
    /// LU, default 11.
    pub lra: Option<f64>,
    /// Written as the comment tag.
    pub ai_label: Option<String>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize)]
pub struct MasterOut {
    pub output: String,
    /// Loudness measured on the written file.
    pub after: Loudness,
    /// True when no tag is left besides muxer basics and the AI label.
    pub metadata_clean: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_tags: Vec<String>,
    pub ai_label: bool,
}

pub struct MasterParams<'a> {
    pub target_lufs: f64,
    pub true_peak: f64,
    pub lra: f64,
    pub ai_label: Option<&'a str>,
}

pub fn validate(p: &MasterParams<'_>) -> Result<(), String> {
    if !(-36.0..=-5.0).contains(&p.target_lufs) {
        return Err("target_lufs must be in [-36, -5]".into());
    }
    if !(-9.0..=0.0).contains(&p.true_peak) {
        return Err("true_peak must be in [-9, 0]".into());
    }
    if !(1.0..=20.0).contains(&p.lra) {
        return Err("lra must be in [1, 20]".into());
    }
    if let Some(l) = p.ai_label
        && (l.trim().is_empty()
            || l.chars().count() > MAX_LABEL_CHARS
            || l.chars().any(char::is_control))
    {
        return Err(format!(
            "ai_label must be 1..={MAX_LABEL_CHARS} printable characters"
        ));
    }
    Ok(())
}

/// The ffmpeg arguments of the approved master step (recipes UGC ad, talking tip, HeyGen):
/// `loudnorm=I=..:TP=..:LRA=.. -c:v copy -c:a aac -b:a 192k -ar 48000 -map_metadata -1 -fflags +bitexact`.
pub fn master_args(input: &Path, p: &MasterParams<'_>) -> Vec<String> {
    let mut args = vec![
        s("-v"),
        s("error"),
        s("-i"),
        input.to_string_lossy().into_owned(),
    ];
    args.push(s("-af"));
    args.push(format!(
        "loudnorm=I={}:TP={}:LRA={}",
        p.target_lufs, p.true_peak, p.lra
    ));
    args.extend(
        [
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-ar",
            "48000",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
            "-fflags",
            "+bitexact",
        ]
        .map(s),
    );
    if let Some(label) = p.ai_label {
        args.push(s("-metadata"));
        args.push(format!("comment={}", label.trim()));
    }
    args.extend(["-movflags", "+faststart"].map(s));
    args
}

pub async fn master_export(
    input: &Path,
    output: &Path,
    p: &MasterParams<'_>,
    overwrite: bool,
    display: &str,
) -> Result<MasterOut, String> {
    validate(p)?;
    let src = probe::probe(input).await?;
    if !src.has_audio {
        return Err("input has no audio stream".into());
    }
    // Measure and inspect the staged file; it is published only when every step succeeded.
    let staged =
        ffmpeg::encode_staged(output, master_args(input, p), ffmpeg::edit_timeout()).await?;
    let after = measure(staged.path()).await?;
    let info = probe::probe(staged.path()).await?;
    let label = p.ai_label.map(str::trim);
    let extra_tags: Vec<String> = info
        .tags
        .iter()
        .filter(|(k, v)| {
            !MUXER_TAGS.contains(&k.as_str()) && !(k == "comment" && Some(v.as_str()) == label)
        })
        .map(|(k, _)| crate::errors::truncate(k, 32))
        .take(8)
        .collect();
    staged.publish(overwrite)?;
    Ok(MasterOut {
        output: echo_path(display),
        after: Loudness {
            i_lufs: round1(after.i_lufs),
            tp_dbtp: round1(after.tp_dbtp),
            lra_lu: round1(after.lra_lu),
        },
        metadata_clean: extra_tags.is_empty(),
        extra_tags,
        ai_label: label.is_some() && info.tags.iter().any(|(k, _)| k == "comment"),
    })
}
