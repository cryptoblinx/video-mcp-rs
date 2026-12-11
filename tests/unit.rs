//! Pure tests: no ffmpeg needed. Every file lives in a temp dir.

use std::path::Path;
use video_mcp_rs::paths::VIDEO_EXTS;
use video_mcp_rs::{Root, audio, edit, errors, probe, qc, sheet};

fn root() -> (tempfile::TempDir, Root) {
    let dir = tempfile::tempdir().unwrap();
    let root = Root::new(dir.path()).unwrap();
    (dir, root)
}

#[test]
fn write_outside_root_creates_nothing() {
    let (dir, root) = root();
    let sibling = dir
        .path()
        .parent()
        .unwrap()
        .join(format!("escape-{}", std::process::id()));
    let rel = format!(
        "../{}/x/out.mp4",
        sibling.file_name().unwrap().to_string_lossy()
    );
    assert!(root.resolve_write(&rel, false, VIDEO_EXTS).is_err());
    assert!(
        root.resolve_write("../../x/out.mp4", false, VIDEO_EXTS)
            .is_err()
    );
    assert!(
        !sibling.exists(),
        "v0.1 bug 1: folder created outside the jail"
    );
}

#[test]
fn write_refuses_absolute_paths() {
    let (dir, root) = root();
    let abs = dir.path().join("out").join("a.mp4");
    assert!(
        root.resolve_write(&abs.to_string_lossy(), false, VIDEO_EXTS)
            .is_err()
    );
    assert!(root.resolve_write("/tmp/a.mp4", false, VIDEO_EXTS).is_err());
}

#[test]
fn writes_land_in_out_folder_only() {
    let (dir, root) = root();
    let p = root
        .resolve_write("sub/deeper/a.mp4", false, VIDEO_EXTS)
        .unwrap();
    assert!(p.starts_with(dir.path().canonicalize().unwrap().join("out")));
    assert!(p.parent().unwrap().is_dir());
    // a leading out/ is the same place
    let q = root
        .resolve_write("out/sub/deeper/a.mp4", false, VIDEO_EXTS)
        .unwrap();
    assert_eq!(p, q);
}

#[test]
fn never_overwrites_without_flag() {
    let (dir, root) = root();
    std::fs::create_dir_all(dir.path().join("out")).unwrap();
    std::fs::write(dir.path().join("out/a.mp4"), b"x").unwrap();
    let e = root.resolve_write("a.mp4", false, VIDEO_EXTS).unwrap_err();
    assert!(e.contains("overwrite"));
    assert!(root.resolve_write("a.mp4", true, VIDEO_EXTS).is_ok());
}

#[test]
fn source_footage_outside_out_is_not_writable() {
    let (dir, root) = root();
    std::fs::write(dir.path().join("raw.mp4"), b"x").unwrap();
    // "raw.mp4" as an output means out/raw.mp4, never the original
    let p = root.resolve_write("raw.mp4", false, VIDEO_EXTS).unwrap();
    assert_ne!(p, dir.path().canonicalize().unwrap().join("raw.mp4"));
}

#[test]
fn read_refuses_escape_and_missing() {
    let (_dir, root) = root();
    assert!(root.resolve_read("../outside.mp4").is_err());
    assert!(root.resolve_read("missing.mp4").is_err());
    assert!(root.resolve_read("").is_err());
    assert!(root.resolve_read(&"a".repeat(600)).is_err());
    assert!(root.resolve_read("a\u{0}b").is_err());
}

#[cfg(unix)]
#[test]
fn symlinked_folder_inside_out_cannot_escape() {
    let (dir, root) = root();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("out")).unwrap();
    std::os::unix::fs::symlink(outside.path(), dir.path().join("out/link")).unwrap();
    assert!(root.resolve_write("link/a.mp4", false, VIDEO_EXTS).is_err());
    assert!(
        root.resolve_write("link/new/a.mp4", false, VIDEO_EXTS)
            .is_err()
    );
    assert!(!outside.path().join("new").exists());
}

#[test]
fn errors_are_short_and_pathless() {
    let root = Path::new(r"C:\Users\someone\media");
    let msg = format!(
        "ffmpeg failed: {}\\clip.mp4: No such file | {}/x.mp4 {}",
        root.display(),
        r"C:/Users/someone/media",
        "z".repeat(600)
    );
    let e = errors::clean(&msg, root);
    assert!(e.chars().count() <= errors::MAX_ERROR_CHARS);
    assert!(!e.contains("someone"), "{e}");
    assert!(e.contains("<root>"));
}

#[test]
fn verbatim_prefix_is_removed() {
    let e = errors::clean(r"open \\?\C:\r\a.mp4 failed", Path::new(r"\\?\C:\r"));
    assert_eq!(e, "open <root>\\a.mp4 failed");
}

#[test]
fn echo_path_is_capped() {
    let long = format!("{}/clip.mp4", "d".repeat(400));
    let e = probe::echo_path(&long);
    assert!(e.len() <= probe::MAX_ECHO_PATH);
    let cjk = format!("{}/clip.mp4", "視".repeat(200));
    assert!(probe::echo_path(&cjk).len() <= probe::MAX_ECHO_PATH);
    assert!(e.ends_with("clip.mp4"));
}

#[test]
fn ratio_parses_frame_rates() {
    assert_eq!(probe::ratio("25/1"), Some(25.0));
    assert!((probe::ratio("30000/1001").unwrap() - 29.97).abs() < 0.001);
    assert_eq!(probe::ratio("0/0"), None);
}

#[test]
fn loudness_summary_parses() {
    let stderr = "[Parsed_ebur128_0 @ x] Summary:\n\n  Integrated loudness:\n    I:         -21.8 LUFS\n    Threshold: -31.8 LUFS\n\n  Loudness range:\n    LRA:        20.0 LU\n    Threshold: -41.8 LUFS\n\n  True peak:\n    Peak:      -17.7 dBFS\n";
    let l = audio::parse_summary(stderr).unwrap();
    assert_eq!((l.i_lufs, l.lra_lu, l.tp_dbtp), (-21.8, 20.0, -17.7));
    assert!(audio::parse_summary("no summary here").is_none());
}

#[test]
fn master_rejects_bad_targets() {
    let ok = audio::MasterParams {
        target_lufs: -14.0,
        true_peak: -1.5,
        lra: 11.0,
        ai_label: None,
    };
    assert!(audio::validate(&ok).is_ok());
    for bad in [
        audio::MasterParams {
            target_lufs: -1.0,
            ..ok
        },
        audio::MasterParams {
            target_lufs: f64::NAN,
            ..ok
        },
        audio::MasterParams {
            true_peak: 2.0,
            ..ok
        },
        audio::MasterParams { lra: 0.0, ..ok },
        audio::MasterParams {
            ai_label: Some(""),
            ..ok
        },
        audio::MasterParams {
            ai_label: Some("a\nb"),
            ..ok
        },
    ] {
        assert!(audio::validate(&bad).is_err());
    }
}

#[test]
fn master_args_match_the_approved_recipe() {
    let p = audio::MasterParams {
        target_lufs: -14.0,
        true_peak: -1.5,
        lra: 11.0,
        ai_label: Some("AI-generated content"),
    };
    let a = audio::master_args(Path::new("in.mp4"), &p).join(" ");
    assert!(a.contains("loudnorm=I=-14:TP=-1.5:LRA=11"), "{a}");
    for part in [
        "-c:v copy",
        "-c:a aac",
        "-b:a 192k",
        "-ar 48000",
        "-map_metadata -1",
        "-fflags +bitexact",
        "comment=AI-generated content",
    ] {
        assert!(a.contains(part), "missing {part}");
    }
}

#[test]
fn contact_sheet_always_ends_on_last_frame() {
    assert_eq!(sheet::pick_frames(75, 36).last(), Some(&74));
    assert_eq!(sheet::pick_frames(75, 36)[0], 0);
    assert_eq!(sheet::pick_frames(10, 36), (0..10).collect::<Vec<_>>());
    assert_eq!(sheet::pick_frames(5, 1), vec![4]);
    assert!(sheet::pick_frames(0, 9).is_empty());
    let p = sheet::pick_frames(1000, 9);
    assert_eq!(p.len(), 9);
    assert!(p.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn qc_sample_times_match_qc_gate() {
    assert_eq!(qc::sample_times(Some(10.0)), vec![0.0, 2.5, 5.0, 7.5, 9.9]);
    assert_eq!(qc::sample_times(None), vec![0.0]);
}

#[test]
fn qc_band_energy_flags_busy_bottom() {
    let (w, h) = (270usize, 480usize);
    let mut frame = vec![128u8; w * h];
    // stripes in the bottom band only, like burned-in captions under the chrome
    for y in 400..h {
        for x in 0..w {
            frame[y * w + x] = if x % 2 == 0 { 0 } else { 255 };
        }
    }
    let (top, mid, bottom) = qc::band_energies(&frame, w, h);
    assert_eq!((top, mid), (0.0, 0.0));
    assert!(bottom > 1.5);
}

#[test]
fn qc_finds_comfy_prompt_in_png_chunks() {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let body = b"prompt\x00{\"class_type\": \"KSampler\"}".to_vec();
    png.extend((body.len() as u32).to_be_bytes());
    png.extend(b"tEXt");
    png.extend(&body);
    png.extend([0, 0, 0, 0]);
    let chunks = qc::png_text_chunks(&png);
    assert_eq!(chunks.len(), 1);
    assert!(qc::is_generator_text(&chunks[0].0, &chunks[0].1));
    assert!(!qc::is_generator_text("title", b"holiday reel"));
}

#[test]
fn qc_aspect_parsing() {
    assert_eq!(qc::parse_aspect(None).unwrap(), (9, 16));
    assert_eq!(qc::parse_aspect(Some("16:9")).unwrap(), (16, 9));
    assert!(qc::parse_aspect(Some("16x9")).is_err());
    assert!(qc::parse_aspect(Some("0:9")).is_err());
}

#[test]
fn qc_answer_stays_under_600_bytes() {
    let checks = (0..20)
        .map(|_| qc::Check {
            check: "safe_zone",
            verdict: qc::Verdict::Warn,
            detail: "x".repeat(300),
        })
        .collect();
    let out = qc::summarize(&"p".repeat(400), None, checks);
    let j = serde_json::to_string(&out).unwrap();
    assert!(j.len() <= qc::MAX_ANSWER_BYTES, "{}", j.len());
    assert!(out.more > 0);
}

#[test]
fn concat_spots_the_first_mismatch() {
    let a = probe::MediaInfo {
        width: Some(1080),
        height: Some(1920),
        fps_raw: Some("25/1".into()),
        vcodec: Some("h264".into()),
        ..Default::default()
    };
    let b = probe::MediaInfo {
        fps_raw: Some("30/1".into()),
        ..a.clone()
    };
    assert!(edit::first_mismatch(&[a.clone(), a.clone()]).is_none());
    let m = edit::first_mismatch(&[a, b]).unwrap();
    assert!(m.contains("input 2 fps 30/1"), "{m}");
}

#[test]
fn network_and_device_paths_are_refused_before_any_io() {
    let (_dir, root) = root();
    for p in [
        r"\\attacker\share\x.mp4",
        "//attacker/share/x.mp4",
        r"\\?\C:\Windows\win.ini",
        r"\\.\pipe\x",
    ] {
        let e = root.resolve_read(p).unwrap_err();
        assert!(e.contains("network") || e.contains("escapes"), "{p}: {e}");
    }
}

#[test]
fn absolute_read_outside_root_is_refused_by_text() {
    let (_dir, root) = root();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join("x.mp4"), b"x").unwrap();
    let e = root
        .resolve_read(&other.path().join("x.mp4").to_string_lossy())
        .unwrap_err();
    assert!(e.contains("escapes"), "{e}");
}

#[test]
fn write_names_are_restricted() {
    let (_dir, root) = root();
    assert!(root.resolve_write("a%d.mp4", false, VIDEO_EXTS).is_err());
    assert!(root.resolve_write("a.m3u8", false, VIDEO_EXTS).is_err());
    assert!(root.resolve_write("a.png", false, VIDEO_EXTS).is_err());
    assert!(root.resolve_write("noext", false, VIDEO_EXTS).is_err());
    assert!(
        root.resolve_write("a.mp4:stream", false, VIDEO_EXTS)
            .is_err()
    );
    assert!(root.resolve_write("dir./a.mp4", false, VIDEO_EXTS).is_err());
    assert!(
        root.resolve_write("a.PNG", false, video_mcp_rs::paths::PNG_EXTS)
            .is_ok()
    );
    // a leading OUT/ is the out folder whatever its case
    let p = root.resolve_write("OUT/x.mp4", false, VIDEO_EXTS).unwrap();
    assert!(!p.to_string_lossy().contains("OUT"));
}

#[cfg(unix)]
#[test]
fn out_linked_back_to_root_is_refused() {
    let (dir, root) = root();
    std::os::unix::fs::symlink(dir.path(), dir.path().join("out")).unwrap();
    assert!(root.resolve_write("a.mp4", false, VIDEO_EXTS).is_err());
}

#[test]
fn every_input_is_whitelisted() {
    use video_mcp_rs::ffmpeg::harden;
    let args: Vec<String> = ["-i", "a.mp4", "-i", "b.mp4", "out.mp4"]
        .map(String::from)
        .to_vec();
    let h = harden("ffmpeg", &args);
    assert_eq!(h[0], "-nostdin");
    assert_eq!(h.iter().filter(|a| *a == "-protocol_whitelist").count(), 2);
    assert_eq!(h.iter().filter(|a| *a == "-format_whitelist").count(), 2);
    let p = harden("ffprobe", &["x.mp4".to_string()]);
    assert_eq!(p[..2], ["-protocol_whitelist", "file"]);
    // a caller's own whitelist (concat) is kept, not doubled
    let c: Vec<String> = ["-format_whitelist", "concat,mov", "-i", "l.txt"]
        .map(String::from)
        .to_vec();
    assert_eq!(
        harden("ffmpeg", &c)
            .iter()
            .filter(|a| *a == "-format_whitelist")
            .count(),
        1
    );
}

#[test]
fn publish_never_clobbers_without_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("a.mp4");
    std::fs::write(&target, b"original").unwrap();
    let tmp = video_mcp_rs::ffmpeg::temp_sibling(&target, None);
    std::fs::write(&tmp, b"new").unwrap();
    let staged = video_mcp_rs::ffmpeg::Staged::from_parts(tmp.clone(), target.clone());
    let e = staged.publish(false).unwrap_err();
    assert!(e.contains("overwrite"), "{e}");
    assert_eq!(std::fs::read(&target).unwrap(), b"original");
    assert!(!tmp.exists(), "temp file left behind");
}

#[test]
fn spec_check_keeps_failures_when_trimming() {
    let mut checks: Vec<qc::Check> = (0..20)
        .map(|_| qc::Check {
            check: "safe_zone",
            verdict: qc::Verdict::Warn,
            detail: "x".repeat(300),
        })
        .collect();
    checks.push(qc::Check {
        check: "metadata_clean",
        verdict: qc::Verdict::Fail,
        detail: "tag prompt".into(),
    });
    let out = qc::summarize("p.mp4", None, checks);
    assert_eq!(out.issues[0].check, "metadata_clean");
}

#[test]
fn itxt_prompt_is_found() {
    let mut body = b"parameters\x00".to_vec();
    body.extend([0u8, 0]); // not compressed, method 0
    body.extend(b"en\x00\x00");
    body.extend(b"{\"workflow\": 1}");
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend((body.len() as u32).to_be_bytes());
    png.extend(b"iTXt");
    png.extend(&body);
    png.extend([0, 0, 0, 0]);
    let chunks = qc::png_text_chunks(&png);
    assert_eq!(chunks[0].1, b"{\"workflow\": 1}");
}

#[test]
fn parallel_first_writes_both_succeed() {
    let (_dir, root) = root();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let r = root.clone();
            std::thread::spawn(move || {
                r.resolve_write(&format!("same/sub/{i}.mp4"), false, VIDEO_EXTS)
            })
        })
        .collect();
    for h in handles {
        assert!(h.join().unwrap().is_ok());
    }
}
