//! Bang-motion export → video-mcp-rs probe/cut metrics.

use std::path::PathBuf;
use video_mcp_rs::ffmpeg;

fn motion_mp4() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("demo/motion/unable-to-wander.mp4")
}

#[tokio::test]
async fn probe_and_cut_bang_motion_export() {
    let src = motion_mp4();
    assert!(src.exists(), "run demo/motion/export.mjs first");

    let probe = ffmpeg::probe(&src, "motion/unable-to-wander.mp4")
        .await
        .expect("probe");
    println!(
        "bang-motion full: dur={:?}s size={:?}B result_chars={} codec={:?}",
        probe.duration_secs, probe.size_bytes, probe.result_chars, probe.video_codec
    );
    assert!(probe.result_chars < 2_000);
    assert!(probe.duration_secs.unwrap_or(0.0) > 20.0);

    let cut_path = src.with_file_name("unable-to-wander-measure-beat.mp4");
    let cut = ffmpeg::cut(&src, &cut_path, 4.0, 6.0, "motion/unable-to-wander-measure-beat.mp4")
        .await
        .expect("cut measure beat");
    println!(
        "cut measure-beat: dur={:?}s result_chars={} out={}",
        cut.duration_secs,
        cut.result_chars,
        cut_path.display()
    );
    assert!(cut_path.exists());
}
