# video-mcp-rs

Agent Raft **video plank**: local `ffmpeg` tools an AI agent can use on real footage without being able to wander off.
Seven one-job tools over MCP (stdio): **probe**, **cut**, **concat**, **spec_check**, **loudness**, **master_export**, **contact_sheet**.

They are the finishing steps of the short-form video recipes we run at Aura Media (AI UGC ad, talking tip, HeyGen 9:16 with captions),
moved out of a pile of one-off scripts into one small binary with hard limits.

> v0.2.0 status: tools, tests and measurements done. Recipes (`run_recipe`) and the long README with examples come next.

## Tools

| Tool | Writes? | What it answers |
|---|---|---|
| `probe` | no | duration, size, fps, codecs, bytes |
| `spec_check` | no | pass / warn / fail and only the failing checks: aspect, 1080x1920, H.264 + AAC, duration bounds, duration vs a reference (±0.05 s), fps, audio track, 9:16 safe zone, generator prompt/workflow text hidden in the file |
| `loudness` | no | EBU R128 integrated LUFS, true peak, loudness range |
| `master_export` | `out/` | final master: `loudnorm` to the recipe's target, video copied, AAC 192k 48 kHz, all metadata stripped, optional AI label; returns the loudness measured on the result |
| `contact_sheet` | `out/` | one PNG grid of evenly spaced frames that always ends on the last frame |
| `cut` | `out/` | a clip; `mode: "copy"` (fast, keyframe start) or `"exact"` (re-encode, frame-accurate) |
| `concat` | `out/` | clips joined without re-encoding; refuses inputs whose size, fps or codecs differ |

`spec_check` is a port of our `qc_gate.py` + `media_meta.py` (same checks and thresholds: safe zone 0.193–0.778 of the height,
busy band ×1.5 the middle, ComfyUI prompt/workflow needles). `master_export` runs the exact master command of our approved recipes.
The loudness target is a parameter: final reels go to −14 LUFS; loose voices are prepared at −16 before mixing.

## What the agent cannot do

- **Read outside `VIDEO_MCP_ROOT` or write outside `VIDEO_MCP_ROOT/out/`.** Output paths are relative to `out/`; `..`, absolute paths and links that lead out are refused, and no folder is created before the check.
- **Overwrite anything** unless it passes `overwrite: true`, and even then only inside `out/`. Encodes go to a temporary file and are renamed at the end, so a failed or cancelled run never leaves half a file or destroys the old one.
- **Hang the server.** Every ffmpeg run has a time limit (`VIDEO_MCP_TIMEOUT_SECS`, default 600) and is killed on timeout or when the client cancels.
- **Flood its own context.** Answers are small fixed-shape JSON (`spec_check` ≤ 600 bytes); errors are ≤ 300 characters and never contain an absolute path.
- **Reach the network.** Nothing here talks to anything but the local `ffmpeg` / `ffprobe`.

## Caps

| Limit | Value |
|---|---|
| `cut` length | 120 s |
| `concat` inputs | 12 |
| `contact_sheet` grid | 12 × 8, thumbs 80–480 px |
| `master_export` target | −36 … −5 LUFS, TP −9 … 0, LRA 1 … 20 |
| Answer | `spec_check` ≤ 600 bytes; echoed paths ≤ 120 chars |
| Error | ≤ 300 chars, root replaced by `<root>` |
| ffmpeg time | `VIDEO_MCP_TIMEOUT_SECS` (1–3600, default 600) |

## Measured

See [docs/measurements-v0.2.0.md](docs/measurements-v0.2.0.md): bytes per answer against the Bash commands agents run today,
`tools/list` size, server memory, p50/p95 time with the same work on both sides, and equivalence with today's scripts
(`framemd5`, ffprobe facts and loudness for the master; check-by-check verdicts against `qc_gate.py`).
Re-run with `python -I bin/bench.py --help`.

## Configure

Needs `ffmpeg` and `ffprobe` on `PATH`.

```json
{
  "mcpServers": {
    "video": {
      "command": "video-mcp-rs",
      "env": { "VIDEO_MCP_ROOT": "C:/Users/you/videos" }
    }
  }
}
```

## Develop

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Tests make their own synthetic clips (test pattern + tone) in temp folders; nothing is written into the repo.
The MCP tests skip when ffmpeg is missing, unless `VIDEO_MCP_REQUIRE_FFMPEG` is set (CI sets it).

## License

MIT OR Apache-2.0.
