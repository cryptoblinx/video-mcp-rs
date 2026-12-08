# STE100 matrix — 60s comparison reel

## Goal
Show three ideas. For each idea: **without the tool** then **with the tool**. End with a scorecard of time, effort, context, spend.

## Language
ASD-STE100 style for a child: short sentences. One idea per line. No slang. Words a child can see as a picture.

## Structure (60s)
| t | Beat |
| --- | --- |
| 0–9 | Idea 1 without — big paper pile falls |
| 9–18 | Idea 1 with — one small cut card works |
| 18–27 | Idea 2 without — word jar spills |
| 27–36 | Idea 2 with — jar stops at a small mark |
| 36–45 | Idea 3 without — feet leave the chalk path |
| 45–54 | Idea 3 with — feet stay on the path |
| 54–60 | Scorecard — measured numbers |

## Pipelines to measure
- **With tool:** `video-mcp-rs` probe/cut only; tiny JSON; root jail.
- **Without tool:** raw `ffprobe` full JSON + long `ffmpeg -h` style context; no jail.
