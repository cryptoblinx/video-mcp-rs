//! `contact_sheet`: one PNG grid of evenly spaced frames, always ending on the very last frame
//! (rule `feedback-frame-qc-sampling`: the end of a clip is where hands, eyes and captions break).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::ffmpeg::{self, s};
use crate::probe::{self, echo_path, round3};

pub const MAX_COLS: u32 = 12;
pub const MAX_ROWS: u32 = 8;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SheetArgs {
    pub input: String,
    /// .png
    pub output: String,
    /// 1-12, default 9.
    pub cols: Option<u32>,
    /// 1-8, default 4.
    pub rows: Option<u32>,
    /// 80-480, default 240.
    pub thumb_width: Option<u32>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize)]
pub struct SheetOut {
    pub output: String,
    pub frames: usize,
    pub grid: String,
    pub includes_last: bool,
    pub last_frame_secs: f64,
    /// True when the file has no frame count and it was estimated from duration × fps
    /// (then `includes_last` is a best guess).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub estimated: bool,
}

/// Evenly spaced frame numbers from 0 to `total - 1`, both ends included, no repeats.
pub fn pick_frames(total: u64, slots: u64) -> Vec<u64> {
    if total == 0 || slots == 0 {
        return Vec::new();
    }
    let n = slots.min(total);
    if n == 1 {
        return vec![total - 1];
    }
    let mut v: Vec<u64> = (0..n)
        .map(|i| ((i as f64) * ((total - 1) as f64) / ((n - 1) as f64)).round() as u64)
        .collect();
    v.dedup();
    v
}

/// (cols, rows, thumb width) after defaults; checked before any output folder exists.
pub fn check_args(a: &SheetArgs) -> Result<(u32, u32, u32), String> {
    let cols = a.cols.unwrap_or(9);
    let rows = a.rows.unwrap_or(4);
    let thumb = a.thumb_width.unwrap_or(240);
    if !(1..=MAX_COLS).contains(&cols) || !(1..=MAX_ROWS).contains(&rows) {
        return Err(format!("cols must be 1..={MAX_COLS}, rows 1..={MAX_ROWS}"));
    }
    if !(80..=480).contains(&thumb) {
        return Err("thumb_width must be 80..=480".into());
    }
    Ok((cols, rows, thumb))
}

pub async fn contact_sheet(
    input: &Path,
    output: &Path,
    a: &SheetArgs,
    display: &str,
) -> Result<SheetOut, String> {
    let (cols, rows, thumb) = check_args(a)?;
    let m = probe::probe(input).await?;
    if !m.has_video {
        return Err("input has no video stream".into());
    }
    let fps = m.fps.ok_or("unknown frame rate")?;
    let counted = m.nb_frames.filter(|n| *n > 0);
    let total = counted
        .or_else(|| m.duration.map(|d| (d * fps).round() as u64))
        .filter(|n| *n > 0)
        .ok_or("unknown frame count")?;
    let picks = pick_frames(total, u64::from(cols * rows));
    let n = picks.len() as u32;
    let used_cols = cols.min(n);
    let used_rows = n.div_ceil(used_cols);
    let select = picks
        .iter()
        .map(|i| format!("eq(n,{i})"))
        .collect::<Vec<_>>()
        .join("+");
    let vf = format!("select='{select}',scale={thumb}:-2,tile={used_cols}x{used_rows}");
    let args = vec![
        s("-v"),
        s("error"),
        s("-i"),
        input.to_string_lossy().into_owned(),
        s("-vf"),
        vf,
        s("-fps_mode"),
        s("vfr"),
        s("-frames:v"),
        s("1"),
        s("-update"),
        s("1"),
    ];
    ffmpeg::encode_to(output, args, ffmpeg::edit_timeout(), a.overwrite).await?;
    let last = *picks.last().unwrap_or(&0);
    Ok(SheetOut {
        output: echo_path(display),
        frames: picks.len(),
        grid: format!("{used_cols}x{used_rows}"),
        includes_last: last + 1 == total,
        last_frame_secs: round3(last as f64 / fps),
        estimated: counted.is_none(),
    })
}
