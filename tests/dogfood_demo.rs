//! End-to-end dogfood: title cards → concat → probe, print metrics.

use std::path::PathBuf;
use video_mcp_rs::ffmpeg;

fn demo_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("demo")
}

#[tokio::test]
async fn builds_problem_metric_video() {
    let root = demo_dir();
    std::fs::create_dir_all(&root).unwrap();

    let card1 = root.join("01-problem.mp4");
    let card2 = root.join("02-metric.mp4");
    let card3 = root.join("03-fix.mp4");
    let final_out = root.join("agent-raft-video-plank-demo.mp4");

    let e1 = ffmpeg::title_card(
        &card1,
        "Problem - Make dumps burn tokens",
        "Agents need edit ops not blueprints",
        2.5,
        "01-problem.mp4",
    )
    .await
    .expect("title 1");

    let e2 = ffmpeg::title_card(
        &card2,
        "Measure - result_chars not essays",
        "Tiny JSON beat pasting scenarios",
        2.5,
        "02-metric.mp4",
    )
    .await
    .expect("title 2");

    let e3 = ffmpeg::title_card(
        &card3,
        "Fix - video-mcp-rs under root jail",
        "probe cut concat - zero egress",
        2.5,
        "03-fix.mp4",
    )
    .await
    .expect("title 3");

    let cat = ffmpeg::concat(
        &[card1.clone(), card2.clone(), card3.clone()],
        &final_out,
        "agent-raft-video-plank-demo.mp4",
    )
    .await
    .expect("concat");

    let probe = ffmpeg::probe(&final_out, "agent-raft-video-plank-demo.mp4")
        .await
        .expect("probe");

    // Cut middle card as a secondary proof.
    let cut_out = root.join("02-metric-cut.mp4");
    let cut = ffmpeg::cut(&card2, &cut_out, 0.0, 1.5, "02-metric-cut.mp4")
        .await
        .expect("cut");

    println!("=== dogfood metrics (why this plank) ===");
    println!(
        "title_card result_chars: {} / {} / {}",
        e1.result_chars, e2.result_chars, e3.result_chars
    );
    println!("concat result_chars: {}", cat.result_chars);
    println!("cut result_chars: {}", cut.result_chars);
    println!(
        "final probe: duration={:?}s size={:?}B result_chars={} codecs={:?}/{:?}",
        probe.duration_secs,
        probe.size_bytes,
        probe.result_chars,
        probe.video_codec,
        probe.audio_codec
    );
    println!("output: {}", final_out.display());

    assert!(final_out.exists());
    assert!(probe.result_chars < 2_000);
    assert!(e1.result_chars < 800);
    assert!(probe.duration_secs.unwrap_or(0.0) > 5.0);
}
