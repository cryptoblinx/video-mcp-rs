# With the tool vs without the tool

STE100 English. Six story beats + scorecard. Built with bang-motion timeline, Playwright frame export, ffmpeg, and a `video-mcp-rs`-style finish path.

## Files

| File | What |
| --- | --- |
| `ste100-with-vs-without-9x16.mp4` | Full ~60s reel **1080×1920** (phone) |
| `ste100-with-vs-without.mp4` | Old broken landscape dogfood (mixed sizes) — ignore |
| `chapters/1a-desk-without-finished.mp4` | Idea 1 without |
| `chapters/1b-desk-with-finished.mp4` | Idea 1 with |
| `chapters/2a-jar-without-finished.mp4` | Idea 2 without |
| `chapters/2b-jar-with-finished.mp4` | Idea 2 with |
| `chapters/3a-path-without-finished.mp4` | Idea 3 without |
| `chapters/3b-path-with-finished.mp4` | Idea 3 with |
| `index.html` | Live scrub (`?debug=1`) |
| `pipeline-logs/metrics.json` | Probe/cut context measurement |

## Story beats

| # | Idea | Path | Picture |
| --- | --- | --- | --- |
| 1a | Desk | Without | Paper pile falls |
| 1b | Desk | With | One small cut card |
| 2a | Jar | Without | Jar spills |
| 2b | Jar | With | Jar stops at a mark |
| 3a | Path | Without | Feet leave chalk path |
| 3b | Path | With | Feet stay on the path |

## Measured — finishing step (probe + cut sample)

| Metric | Without (raw ffprobe/ffmpeg) | With (compact tool style) |
| --- | ---: | ---: |
| Time | 0.2s wall | 0.1s wall (~3.8×) |
| Effort | 3 steps + flags | 2 named tools |
| Context | **11,265** chars | **211** chars (**~53×** smaller) |
| Spend | local · re-encode | local · stream-copy |

## Measured — chapter finish pass on this reel

Same rendered chapter, then finish:

| Chapter | Mode | Finish wall |
| --- | --- | ---: |
| 1a desk | without (re-encode) | 476 ms |
| 1b desk | with (stream copy) | 119 ms |
| 2a jar | without | 615 ms |
| 2b jar | with | 110 ms |
| 3a path | without | 406 ms |
| 3b path | with | 157 ms |

**Average finish:** without ~499 ms · with ~129 ms (~**3.9×**).

Render time is dominated by Playwright screenshots (same for both stories). The tool win shows up in **context size** and **finish effort**, not in inventing the motion.

## How to read spend

No cloud bill on either path. You still “pay”:

- **Without:** tokens (huge JSON/help) + CPU re-encode + flag mistakes.
- **With:** tiny JSON + root jail + stream-copy when possible.
