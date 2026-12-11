//! End to end over MCP stdio, on synthetic clips in a temp dir. Needs ffmpeg on PATH
//! (skipped without it, unless VIDEO_MCP_REQUIRE_FFMPEG is set, as in CI).

mod common;

use common::{Client, ffmpeg, fixtures, have_ffmpeg};
use serde_json::json;

fn client() -> Option<Client> {
    have_ffmpeg().then(|| Client::start(&fixtures().path(), &[]))
}

#[test]
fn tools_list_is_small_and_has_the_eight_tools() {
    let Some(mut c) = client() else { return };
    let (raw, r) = c.request_raw("tools/list", json!({}));
    let mut names: Vec<&str> = r["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "concat",
            "contact_sheet",
            "cut",
            "loudness",
            "master_export",
            "probe",
            "run_recipe",
            "spec_check"
        ]
    );
    let tools_bytes = serde_json::to_string(&r["tools"]).unwrap().len();
    println!(
        "tools/list: {tools_bytes} bytes of tools, {} bytes on the wire",
        raw.len()
    );
    assert!(
        tools_bytes <= 3072,
        "tools/list grew to {tools_bytes} bytes"
    );
}

#[test]
fn probe_is_compact() {
    let Some(mut c) = client() else { return };
    let (err, text) = c.call("probe", json!({"path": "reel.mp4"}));
    assert!(!err, "{text}");
    assert!(text.len() <= 600);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64(), v["fps"].as_f64()),
        (Some(1080), Some(1920), Some(25.0))
    );
}

#[test]
fn cut_writes_into_out_and_never_overwrites() {
    let Some(mut c) = client() else { return };
    let root = fixtures().path();
    let v = c.ok("cut", json!({"input": "reel.mp4", "output": "cut/exact.mp4", "start_secs": 0.52, "duration_secs": 1.5, "mode": "exact"}));
    assert_eq!(v["output"], "out/cut/exact.mp4");
    let d = v["duration_secs"].as_f64().unwrap();
    assert!((d - 1.5).abs() <= 0.05, "exact cut is {d}s");
    assert!(root.join("out/cut/exact.mp4").is_file());

    let (err, text) = c.call("cut", json!({"input": "reel.mp4", "output": "cut/exact.mp4", "start_secs": 0, "duration_secs": 1}));
    assert!(err && text.contains("overwrite"), "{text}");
    let v = c.ok("cut", json!({"input": "reel.mp4", "output": "cut/exact.mp4", "start_secs": 0, "duration_secs": 1, "overwrite": true}));
    assert!(v["duration_secs"].as_f64().unwrap() <= 1.2);

    // copy mode still works
    c.ok(
        "cut",
        json!({"input": "reel.mp4", "output": "cut/copy.mp4", "start_secs": 1, "duration_secs": 2}),
    );
    // nothing half-written left behind
    let leftovers: Vec<_> = std::fs::read_dir(root.join("out/cut"))
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains(".part-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn escapes_are_refused_with_short_pathless_errors() {
    let Some(mut c) = client() else { return };
    let root = fixtures().path();
    let outside = root.parent().unwrap().join("vmcp-escape-probe");
    for (tool, args) in [
        (
            "cut",
            json!({"input": "reel.mp4", "output": "../vmcp-escape-probe/a.mp4", "start_secs": 0, "duration_secs": 1}),
        ),
        (
            "cut",
            json!({"input": "reel.mp4", "output": "../../vmcp-escape-probe/a.mp4", "start_secs": 0, "duration_secs": 1}),
        ),
        (
            "cut",
            json!({"input": "reel.mp4", "output": outside.join("a.mp4").to_string_lossy(), "start_secs": 0, "duration_secs": 1}),
        ),
        ("probe", json!({"path": "../outside.mp4"})),
        ("probe", json!({"path": "missing.mp4"})),
        (
            "cut",
            json!({"input": "reel.mp4", "output": "x.mp4", "start_secs": -1, "duration_secs": 1}),
        ),
        (
            "cut",
            json!({"input": "reel.mp4", "output": "x.mp4", "start_secs": 0, "duration_secs": 121}),
        ),
        (
            "concat",
            json!({"inputs": vec!["reel.mp4"; 13], "output": "x.mp4"}),
        ),
        ("loudness", json!({"path": "silent.mp4"})),
    ] {
        let (err, text) = c.call(tool, args.clone());
        assert!(err, "{tool} {args} should fail");
        assert!(text.chars().count() <= 300, "{text}");
        assert!(
            !text.contains(&*root.to_string_lossy()),
            "absolute path leaked: {text}"
        );
    }
    assert!(!outside.exists(), "a folder was created outside the jail");
}

#[test]
fn concat_joins_matching_clips_and_refuses_mixed_ones() {
    let Some(mut c) = client() else { return };
    let v = c.ok(
        "concat",
        json!({"inputs": ["reel.mp4", "reel_b.mp4"], "output": "concat/ok.mp4"}),
    );
    assert!((v["duration_secs"].as_f64().unwrap() - 6.0).abs() < 0.2);
    let (err, text) = c.call(
        "concat",
        json!({"inputs": ["reel.mp4", "land.mp4"], "output": "concat/bad.mp4"}),
    );
    assert!(err && text.contains("size"), "{text}");
    assert!(!fixtures().path().join("out/concat/bad.mp4").exists());
}

#[test]
fn spec_check_passes_a_clean_reel_and_flags_problems() {
    let Some(mut c) = client() else { return };
    let v = c.ok("spec_check", json!({"path": "reel.mp4", "fps": 25}));
    assert_ne!(v["verdict"], "fail", "{v}");

    let v = c.ok("spec_check", json!({"path": "land.mp4"}));
    assert_eq!(v["verdict"], "fail");
    let failing: Vec<&str> = v["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["check"].as_str().unwrap())
        .collect();
    assert!(
        failing.contains(&"aspect") && failing.contains(&"size"),
        "{v}"
    );

    let v = c.ok("spec_check", json!({"path": "tagged.mp4"}));
    assert!(v["issues"].to_string().contains("metadata_clean"), "{v}");

    let v = c.ok("spec_check", json!({"path": "silent.mp4"}));
    assert!(v["issues"].to_string().contains("\"audio\""), "{v}");

    let v = c.ok(
        "spec_check",
        json!({"path": "reel_b.mp4", "reference": "reel.mp4"}),
    );
    assert!(v["issues"].to_string().contains("reference"), "{v}");

    let v = c.ok(
        "spec_check",
        json!({"path": "land.mp4", "profile": "basic", "aspect": "16:9", "safe_zone": false}),
    );
    assert_eq!(v["verdict"], "pass", "{v}");
}

#[test]
fn loudness_and_master_export() {
    let Some(mut c) = client() else { return };
    let before = c.ok("loudness", json!({"path": "tagged.mp4"}));
    assert!(before["i_lufs"].as_f64().unwrap() < -16.0);

    let v = c.ok("master_export", json!({"input": "tagged.mp4", "output": "master/m.mp4", "target_lufs": -14, "ai_label": "AI-generated content"}));
    let i = v["after"]["i_lufs"].as_f64().unwrap();
    assert!((i + 14.0).abs() <= 1.0, "master at {i} LUFS");
    assert_eq!(v["metadata_clean"], true, "{v}");
    assert_eq!(v["ai_label"], true);

    // the generator prompt that was in the input is gone
    let qc = c.ok(
        "spec_check",
        json!({"path": "out/master/m.mp4", "safe_zone": false}),
    );
    assert!(!qc["issues"].to_string().contains("metadata_clean"), "{qc}");

    let (err, _) = c.call(
        "master_export",
        json!({"input": "tagged.mp4", "output": "master/m.mp4", "target_lufs": -14}),
    );
    assert!(err);
    let (err, text) = c.call(
        "master_export",
        json!({"input": "tagged.mp4", "output": "master/n.mp4", "target_lufs": 0}),
    );
    assert!(err && text.contains("target_lufs"), "{text}");
}

#[test]
fn contact_sheet_includes_the_last_frame() {
    let Some(mut c) = client() else { return };
    let v = c.ok(
        "contact_sheet",
        json!({"input": "reel.mp4", "output": "sheets/reel.png", "cols": 9, "rows": 4}),
    );
    assert_eq!(v["includes_last"], true);
    assert_eq!(v["frames"], 36);
    assert_eq!(v["grid"], "9x4");
    assert!((v["last_frame_secs"].as_f64().unwrap() - 3.96).abs() < 0.001);
    assert!(fixtures().path().join("out/sheets/reel.png").is_file());
    let (err, _) = c.call(
        "contact_sheet",
        json!({"input": "reel.mp4", "output": "sheets/x.jpg"}),
    );
    assert!(err);
}

#[test]
fn slow_ffmpeg_is_killed_at_the_time_limit() {
    if !have_ffmpeg() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let long = dir.path().join("long.mp4").to_string_lossy().into_owned();
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1080x1920:rate=30:duration=60",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        &long,
    ]);
    let mut c = Client::start(dir.path(), &[("VIDEO_MCP_TIMEOUT_SECS", "1")]);
    let t = std::time::Instant::now();
    let (err, text) = c.call("cut", json!({"input": "long.mp4", "output": "slow.mp4", "start_secs": 0, "duration_secs": 60, "mode": "exact"}));
    assert!(err && text.contains("timed out"), "{text}");
    assert!(t.elapsed().as_secs() < 10);
    // On Windows a killed ffmpeg can hold the temp file a moment longer (antivirus, slow
    // runners); the server retries the delete for up to 5 s.
    let out = dir.path().join("out");
    let mut left: Vec<_> = Vec::new();
    for _ in 0..60 {
        left = std::fs::read_dir(&out).unwrap().flatten().collect();
        if left.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(
        left.is_empty(),
        "left behind: {:?}",
        left.iter().map(|e| e.file_name()).collect::<Vec<_>>()
    );
}

#[test]
fn planted_playlists_cannot_pull_in_other_files() {
    let Some(mut c) = client() else { return };
    let root = fixtures().path();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.mp4");
    std::fs::copy(root.join("reel_b.mp4"), &secret).unwrap();
    let s = secret.to_string_lossy().replace('\\', "/");
    std::fs::write(
        root.join("playlist.mp4"),
        format!("#EXTM3U\n#EXTINF:2,\n{s}\n#EXT-X-ENDLIST\n"),
    )
    .unwrap();
    std::fs::write(
        root.join("list.mp4"),
        format!("ffconcat version 1.0\nfile '{s}'\n"),
    )
    .unwrap();
    for f in ["playlist.mp4", "list.mp4"] {
        let (err, text) = c.call("probe", json!({"path": f}));
        assert!(err, "{f} was opened: {text}");
        let (err, _) = c.call("cut", json!({"input": f, "output": format!("{f}.cut.mp4"), "start_secs": 0, "duration_secs": 1}));
        assert!(err);
    }
}

#[test]
fn failed_calls_create_no_folders() {
    let Some(mut c) = client() else { return };
    let out = fixtures().path().join("out");
    let (err, _) = c.call("cut", json!({"input": "reel.mp4", "output": "never/a.mp4", "start_secs": 0, "duration_secs": 999}));
    assert!(err);
    let (err, _) = c.call(
        "contact_sheet",
        json!({"input": "reel.mp4", "output": "never2/a.png", "cols": 99}),
    );
    assert!(err);
    let (err, _) = c.call(
        "concat",
        json!({"inputs": ["reel.mp4", "land.mp4"], "output": "never3/a.mp4"}),
    );
    assert!(err);
    for d in ["never", "never2", "never3"] {
        assert!(!out.join(d).exists(), "{d} was created by a refused call");
    }
}

#[test]
fn enums_survive_schema_compaction() {
    let Some(mut c) = client() else { return };
    let r = c.request("tools/list", json!({}));
    let tool = |n: &str| {
        r["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == n)
            .unwrap()
            .clone()
    };
    assert_eq!(
        tool("cut")["inputSchema"]["properties"]["mode"]["enum"],
        json!(["copy", "exact"])
    );
    assert_eq!(
        tool("spec_check")["inputSchema"]["properties"]["profile"]["enum"],
        json!(["reel-9x16", "basic"])
    );
}

#[test]
fn reel_final_runs_stops_for_the_person_then_finishes() {
    let Some(mut c) = client() else { return };
    let v = c.ok(
        "run_recipe",
        json!({"recipe": "reel-final", "input": "reel.mp4", "name": "rf"}),
    );
    assert_eq!(v["status"], "stopped", "{v}");
    assert_eq!(v["step"], 3);
    assert_eq!(v["from_step"], 4);
    assert!(v["ask"].as_str().unwrap().contains("out/rf/sheet.png"));
    assert!(fixtures().path().join("out/rf/sheet.png").is_file());
    assert!(
        !fixtures().path().join("out/rf/final.mp4").exists(),
        "mastered before the stop"
    );

    let (_, text) = c.call(
        "run_recipe",
        json!({"recipe": "reel-final", "input": "reel.mp4", "name": "rf", "from_step": 4}),
    );
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["status"], "done", "{v}");
    assert!(text.len() <= 800, "{} bytes", text.len());
    assert!(fixtures().path().join("out/rf/final.mp4").is_file());
    let log = std::fs::read_to_string(fixtures().path().join("out/rf/recipe-log.jsonl")).unwrap();
    assert_eq!(log.lines().count(), 5);

    // a second full run refuses to overwrite, unless asked
    let v = c.ok(
        "run_recipe",
        json!({"recipe": "reel-final", "input": "reel.mp4", "name": "rf"}),
    );
    assert_eq!(v["status"], "failed");
    assert!(v["error"].as_str().unwrap().contains("overwrite"));
}

#[test]
fn reel_final_halts_on_a_wrong_format() {
    let Some(mut c) = client() else { return };
    let v = c.ok(
        "run_recipe",
        json!({"recipe": "reel-final", "input": "land.mp4", "name": "rf-land"}),
    );
    assert_eq!(v["status"], "halted", "{v}");
    assert_eq!(v["step"], 1);
    assert!(v["steps"][0].as_str().unwrap().contains("fail"));
}

#[test]
fn voice_prep_levels_to_minus_16() {
    let Some(mut c) = client() else { return };
    let v = c.ok(
        "run_recipe",
        json!({"recipe": "voice-prep", "input": "reel_b.mp4", "name": "vp"}),
    );
    assert_eq!(v["status"], "done", "{v}");
    let l = c.ok("loudness", json!({"path": "out/vp/voice.m4a"}));
    assert!((l["i_lufs"].as_f64().unwrap() + 16.0).abs() <= 1.0, "{l}");
}

#[test]
fn recipe_inputs_are_checked_first() {
    let Some(mut c) = client() else { return };
    for args in [
        json!({"recipe": "nope", "input": "reel.mp4"}),
        json!({"recipe": "reel-final", "input": "reel.mp4", "name": "../escape"}),
        json!({"recipe": "reel-final", "input": "missing.mp4", "name": "rmiss"}),
        json!({"recipe": "heygen-9x16", "input": "reel.mp4", "name": "hg"}),
        json!({"recipe": "reel-final", "input": "reel.mp4", "name": "rz", "from_step": 9}),
    ] {
        let (err, text) = c.call("run_recipe", args.clone());
        assert!(err, "{args}: {text}");
        assert!(text.chars().count() <= 300);
    }
    for d in ["rmiss", "hg", "rz"] {
        assert!(
            !fixtures().path().join("out").join(d).exists(),
            "{d} created by a refused run"
        );
    }
}
