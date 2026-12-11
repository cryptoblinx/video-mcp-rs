# video-mcp-rs measurements (2026-12-11)

Release build, Windows, 3 own sample clips, 10 runs per pair (master: 5).
Bash side = the bytes an agent reads back from the same command run today (stdout + stderr).
Clips without an audio track (no loudness or master rows): reel.

## Fixed cost

- `tools/list`: **2919 bytes** for all 7 tools (~729 tokens), paid once per session.
- Server RSS: **6.9 MiB idle**, **22.0 MiB peak** over the whole run (ffmpeg itself not counted).

## Per answer and time

| Sample | Work | MCP bytes (median / max) | Bash bytes (median) | Ratio | MCP p50 / p95 s | Bash p50 / p95 s | Overhead p50 |
|---|---|---|---|---|---|---|---|
| reel | probe (full ffprobe json) | 121 / 121 | 2669 | 22.1x | 0.050 / 0.068 | 0.049 / 0.070 | +1 ms |
| reel | probe (tight ffprobe) | 121 / 121 | 333 | 2.8x | 0.068 / 0.099 | 0.069 / 0.101 | -1 ms |
| reel | spec_check vs qc_gate.py | 171 / 171 | 443 | 2.6x | 1.560 / 2.956 | 1.802 / 4.239 | -242 ms |
| reel | contact_sheet 9x4 | 102 / 102 | 3791 | 37.2x | 1.882 / 3.422 | 1.812 / 3.197 | +70 ms |
| seedance | probe (full ffprobe json) | 144 / 144 | 4493 | 31.2x | 0.047 / 0.056 | 0.047 / 0.054 | +0 ms |
| seedance | probe (tight ffprobe) | 144 / 144 | 424 | 2.9x | 0.043 / 0.047 | 0.043 / 0.049 | -0 ms |
| seedance | loudness | 66 / 66 | 16009 | 242.6x | 0.139 / 0.155 | 0.196 / 0.211 | -57 ms |
| seedance | spec_check vs qc_gate.py | 102 / 102 | 424 | 4.2x | 0.874 / 1.532 | 0.948 / 1.623 | -74 ms |
| seedance | contact_sheet 9x4 | 103 / 103 | 4000 | 38.8x | 0.971 / 1.481 | 0.874 / 1.451 | +97 ms |
| seedance | master_export -14 | 123 / 123 | 20047 | 163.0x | 0.584 / 0.594 | 0.480 / 0.483 | +104 ms |
| minimax | probe (full ffprobe json) | 144 / 144 | 8446 | 58.7x | 0.046 / 0.055 | 0.044 / 0.053 | +2 ms |
| minimax | probe (tight ffprobe) | 144 / 144 | 426 | 3.0x | 0.047 / 0.053 | 0.046 / 0.049 | +1 ms |
| minimax | loudness | 65 / 65 | 23891 | 367.6x | 0.201 / 0.236 | 0.457 / 0.552 | -256 ms |
| minimax | spec_check vs qc_gate.py | 234 / 234 | 502 | 2.1x | 1.137 / 1.674 | 1.263 / 1.787 | -126 ms |
| minimax | contact_sheet 9x4 | 105 / 105 | 4498 | 42.8x | 1.009 / 1.435 | 0.971 / 1.320 | +38 ms |
| minimax | master_export -14 | 122 / 122 | 27613 | 226.3x | 1.137 / 1.266 | 1.157 / 1.327 | -20 ms |

## Equivalence

### reel

- no audio track: loudness and master_export not run on this clip
- spec_check vs qc_gate.py (5 checks, verdict fail / fail): **identical**

### seedance

- master_export video framemd5: **identical**
- master_export audio framemd5: **identical**
- master_export ffprobe facts: **identical**
- master_export loudness I/TP/LRA: ours (-13.9, -1.5, 2.6), recipe (-13.9, -1.5, 2.6): **identical**
- loudness vs `ebur128=peak=true`: ours (-14.3, -1.1, 2.4), script (-14.3, -1.1, 2.4): **identical**
- spec_check vs qc_gate.py (5 checks, verdict pass / pass): **identical**

### minimax

- master_export video framemd5: **identical**
- master_export audio framemd5: **identical**
- master_export ffprobe facts: **identical**
- master_export loudness I/TP/LRA: ours (-14.3, -5.9, 1.9), recipe (-14.3, -5.9, 1.9): **identical**
- loudness vs `ebur128=peak=true`: ours (-10.4, -2.2, 2.2), script (-10.4, -2.2, 2.2): **identical**
- spec_check vs qc_gate.py (5 checks, verdict fail / fail): **identical**


## Sample answers

`probe` on `reel`:

```json
{"path":"reel.mp4","duration_secs":19.8,"width":1080,"height":1920,"fps":60.0,"video_codec":"h264","size_bytes":17583778}
```

`probe` on `reel`:

```json
{"path":"reel.mp4","duration_secs":19.8,"width":1080,"height":1920,"fps":60.0,"video_codec":"h264","size_bytes":17583778}
```

`spec_check` on `reel`:

```json
{"path":"reel.mp4","verdict":"fail","passed":4,"size":"1080x1920","fps":60.0,"duration_secs":19.8,"issues":[{"check":"audio","verdict":"fail","detail":"no audio stream"}]}
```

`contact_sheet` on `reel`:

```json
{"output":"out/sheet-reel.png","frames":36,"grid":"9x4","includes_last":true,"last_frame_secs":19.783}
```

`loudness` on `seedance`:

```json
{"path":"seedance.mp4","i_lufs":-14.3,"tp_dbtp":-1.1,"lra_lu":2.4}
```

`master_export` on `seedance`:

```json
{"output":"out/m-seedance.mp4","after":{"i_lufs":-13.9,"tp_dbtp":-1.5,"lra_lu":2.6},"metadata_clean":true,"ai_label":false}
```

## Reading these numbers

- **Like with like.** Each row does the same work on both sides: the same ffprobe/ffmpeg filters, the same frames for the contact sheet, the approved recipe master plus its loudness re-check against `master_export` (which also measures). No row compares copying with re-encoding.
- **The honest baseline is the tight ffprobe row** (about 3x), not the full JSON dump (22–59x). The large ratios are on `loudness` and `master_export`, where ffmpeg's stderr log is what an agent reads back today.
- **Time.** The server adds 0–105 ms at p50. Rows where it is faster come from skipping the Python start-up (`spec_check`) and from `framelog=quiet` (`loudness`), not from faster ffmpeg.
- **Targets from the evaluation.** Every answer is ≤ 600 bytes (largest 234). `tools/list` is ≤ 3 KB (2,919 B). Idle RSS is ≤ 10 MB (6.9 MiB). Overhead is ≤ 50 ms on most rows; it is above that on `contact_sheet` (+97 ms) and `master_export` (+104 ms) on the Seedance clip.
- **Samples.** All three are our own: a 9:16 Mesa promo (no audio track), a Seedance take from the Maya/Lía UGC test, and a MiniMax generator take. No client material.

### Not measured yet

- Tokens for a whole task ("make this clip ready to post") with and without the server, and failed agent attempts per task. Both need recorded agent runs. They come with `run_recipe`.
- Linux numbers. CI runs the tests on Linux, but this benchmark ran on Windows only.
