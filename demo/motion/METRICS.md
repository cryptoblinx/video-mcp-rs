# Bang-motion + video-mcp-rs dogfood

## Which problem

Make / ffmpeg-help dumps in the agent prompt burn tokens and let the model wander. The cinematic piece states that; the plank **measures** the fix.

## Pipeline

1. **bang-motion** `index.html` — continuous `#world` camera (not title-card PPT)
2. **export.mjs** — seek-safe GSAP → PNG @24fps → ffmpeg MP4
3. **video-mcp-rs** — `probe` full cut + `cut` the “measure” beat (4s–10s)

## Outputs

| File | Role |
| --- | --- |
| `unable-to-wander.mp4` | Full ~32s opener |
| `unable-to-wander-measure-beat.mp4` | 6s cut via the plank |

Open `index.html?debug=1` to scrub the motion before export.
