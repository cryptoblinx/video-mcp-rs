# video-mcp-rs measurements (2026-12-11)

Release build, Windows, 3 own sample clips, 10 runs per pair (master: 5).
Bash side = the bytes an agent reads back from the same command run today (stdout + stderr).
Clips without an audio track (no loudness or master rows): reel.

## Fixed cost

- `tools/list`: **3018 bytes** for all 8 tools (~754 tokens), paid once per session.
- Server RSS: **7.0 MiB idle**, **21.9 MiB peak** over the whole run (ffmpeg itself not counted).

## Per answer and time

| Sample | Work | MCP bytes (median / max) | Bash bytes (median) | Ratio | MCP p50 / p95 s | Bash p50 / p95 s | Overhead p50 |
|---|---|---|---|---|---|---|---|
| reel | probe (full ffprobe json) | 121 / 121 | 2669 | 22.1x | 0.084 / 0.128 | 0.081 / 0.119 | +3 ms |
| reel | probe (tight ffprobe) | 121 / 121 | 333 | 2.8x | 0.117 / 0.130 | 0.119 / 0.132 | -1 ms |
| reel | spec_check vs qc_gate.py | 171 / 171 | 443 | 2.6x | 2.085 / 2.642 | 1.462 / 3.396 | +624 ms |
| reel | contact_sheet 9x4 | 102 / 102 | 3836 | 37.6x | 1.757 / 2.512 | 1.781 / 2.363 | -24 ms |
| seedance | probe (full ffprobe json) | 144 / 144 | 4493 | 31.2x | 0.070 / 0.088 | 0.072 / 0.546 | -2 ms |
| seedance | probe (tight ffprobe) | 144 / 144 | 424 | 2.9x | 0.071 / 0.095 | 0.077 / 0.092 | -6 ms |
| seedance | loudness | 66 / 66 | 16009 | 242.6x | 0.211 / 0.263 | 0.257 / 0.356 | -46 ms |
| seedance | spec_check vs qc_gate.py | 102 / 102 | 424 | 4.2x | 1.417 / 1.829 | 1.405 / 1.723 | +12 ms |
| seedance | contact_sheet 9x4 | 103 / 103 | 4097 | 39.8x | 1.282 / 1.639 | 1.155 / 1.647 | +126 ms |
| seedance | master_export -14 | 123 / 123 | 20047 | 163.0x | 0.880 / 0.992 | 0.601 / 0.767 | +279 ms |
| minimax | probe (full ffprobe json) | 144 / 144 | 8446 | 58.7x | 0.080 / 0.088 | 0.077 / 0.103 | +3 ms |
| minimax | probe (tight ffprobe) | 144 / 144 | 426 | 3.0x | 0.080 / 0.103 | 0.078 / 0.099 | +2 ms |
| minimax | loudness | 65 / 65 | 23891 | 367.6x | 0.190 / 0.221 | 0.341 / 0.388 | -150 ms |
| minimax | spec_check vs qc_gate.py | 234 / 234 | 502 | 2.1x | 1.721 / 2.194 | 1.458 / 1.757 | +263 ms |
| minimax | contact_sheet 9x4 | 105 / 105 | 4595 | 43.8x | 1.222 / 1.864 | 1.249 / 1.765 | -27 ms |
| minimax | master_export -14 | 122 / 122 | 27495 | 225.4x | 0.877 / 1.084 | 0.813 / 1.049 | +64 ms |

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

- Like with like: each row does the same work on both sides. That means the same ffprobe and ffmpeg filters, the same frames for the contact sheet, and the approved recipe master plus its loudness re-check against `master_export` (which also measures). No row compares copying with re-encoding.
- The honest baseline is the tight ffprobe row (about 3x), not the full JSON dump (22-59x). The large ratios are on `loudness` and `master_export`, where ffmpeg's stderr log is what an agent reads back today.
- Time is noisy on this machine, which was shared with other work while it ran. An earlier run of the same benchmark gave a p50 overhead of 0 to +105 ms on every row (`spec_check` -242 to -74 ms, `master_export` -20 / +104 ms). This run gives up to +624 ms on `spec_check` and +279 ms on `master_export`. Treat overhead as unproven until it is measured on a quiet machine. `master_export` does its own loudness pass and a probe before it publishes; the Bash side here does the loudness pass too.
- Targets from the evaluation:

  | Target | Result |
  |---|---|
  | Every answer ≤ 600 bytes | met (largest is 234) |
  | `tools/list` ≤ 3 KB | met: 3,018 B with 8 tools; 2,919 B with 7 before `run_recipe` |
  | Idle RSS ≤ 10 MB | met: 7.0 MiB |
  | Overhead ≤ 50 ms | not shown, see the timing note above |

- Samples: all three are our own, with no client material.
  - a 9:16 Mesa promo (no audio track)
  - a Seedance take from the Maya/Lía UGC test
  - a MiniMax generator take

### Not measured yet

- Tokens for a whole task ("make this clip ready to post") with and without the server, and failed agent attempts per task. Both need recorded agent runs with `run_recipe`.
- Linux numbers. CI runs the tests on Linux, but this benchmark ran on Windows only.
