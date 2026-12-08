# Dogfood metrics — why this plank

Recorded by `cargo test --test dogfood_demo`.

## Problem under test

Agents editing video via Make / pasted ffmpeg essays burn **tokens** and can **wander** (paths, filters, uploads). We need edit ops that return **tiny JSON** under a **root jail**.

## Measured (this run)

| Step | `result_chars` (tool JSON) |
| --- | ---: |
| title_card ×3 | 144 / 143 / 140 |
| concat | 137 |
| cut | 125 |
| final probe | 219 |

All ≪ 2_000 (probe cap). Final demo **7.56s**, **~41 KB**, h264, local only, **zero egress**.

## Output

`demo/agent-raft-video-plank-demo.mp4` — three cards: Problem → Measure → Fix.
