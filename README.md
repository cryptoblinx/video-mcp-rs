# video-mcp-rs

Local `ffmpeg` tools that an AI agent can use on real footage without being able to wander off.

This is the video plank of [Agent Raft](https://github.com/cryptoblinx/agent-raft): a small Rust binary that speaks MCP over stdio. It has eight one-job tools and four recipes, which are the finishing steps of the short-form video work we do at Aura Media. Before this binary, those steps lived in about fifty Python and shell scripts, five copies of the same loudness check and five ways to make a contact sheet. Now they are one binary with hard limits, and the recipes are plain data files you can read and change.

```
probe · spec_check · loudness · contact_sheet      read only
cut · concat · master_export                       write into out/ only
run_recipe                                         runs a recipe file, stops where a person decides
```

## Why it exists

When an agent edits video with Bash, three things go wrong over and over:

- It reads too much. One `ffmpeg -af ebur128` call prints 16-24 KB of per-frame logs to get three numbers. A full `ffprobe` dump of a phone clip runs 4-8 KB.
- It writes where it shouldn't. `-y` overwrites anything, including the original footage, and a path like `../../` goes wherever it points.
- It forgets the house rules. It masters to −16 when the recipe says −14, skips the last frame when checking a take, or joins clips of different sizes into a broken file.

These tools answer in about 100 bytes, can only write into one folder, and carry the house rules in recipe files.

## What the agent cannot do

- Read outside `VIDEO_MCP_ROOT`, or write outside `VIDEO_MCP_ROOT/out/`. Output paths are relative to `out/`. `..`, absolute paths, network and device paths, and links that lead out are all refused, and no folder is created before the check. `out/` itself must be a real folder, not a link.
- Overwrite anything, unless it passes `overwrite: true`, and even then only inside `out/`. Each encode goes to a hidden temp file and is published at the end. A failed or cancelled run leaves nothing behind and never destroys the file it would have replaced. Without `overwrite`, it also won't clobber a file that appeared while it was encoding.
- Hang the server. Every ffmpeg run has a time limit (`VIDEO_MCP_TIMEOUT_SECS`, default 600 s). ffmpeg is killed on timeout or when the client cancels.
- Smuggle in other files. Every input is opened with ffmpeg's `file` protocol only and a list of media containers. A playlist or concat file planted under the root, even one named `.mp4`, is refused.
- Flood its own context. Answers are small JSON with a fixed shape: `spec_check` stays under 600 bytes, and failures are listed before warnings. Errors are at most 300 characters and never show an absolute path.
- Reach the network. The tools only ever talk to the local `ffmpeg` and `ffprobe`.

## Tools

| Tool | Writes | Answers |
|---|---|---|
| `probe` | no | duration, size, fps, codecs, bytes |
| `spec_check` | no | `pass` / `warn` / `fail` and only the checks that did not pass: aspect, 1080×1920, H.264 + AAC, duration bounds, video length against a reference (±0.05 s), fps, audio track, the 9:16 safe zone, and generator prompt or workflow text hidden in the file |
| `loudness` | no | EBU R128 integrated LUFS, true peak, loudness range |
| `contact_sheet` | `out/` | a PNG grid of evenly spaced frames that always ends on the very last frame |
| `master_export` | `out/` | the final master: `loudnorm` to the target the recipe gives, video copied untouched, AAC 192k at 48 kHz, every tag stripped, optional AI label, and the loudness measured on the result before it is published |
| `cut` | `out/` | a clip. `mode: "copy"` is fast and starts on a keyframe; `mode: "exact"` re-encodes for a frame-accurate start and length |
| `concat` | `out/` | clips joined without re-encoding. It refuses inputs whose size, fps, codecs, sample rate or stream count differ, instead of writing a broken file |
| `run_recipe` | `out/{name}/` | runs a recipe step by step and stops where a person has to look |

`spec_check` is a port of our `qc_gate.py` and `media_meta.py`, with the same checks and thresholds. `master_export` runs the master command from our approved recipes, flag for flag. Both are checked against the scripts they replace (see [Measured](#measured)).

## Recipes

A recipe is one TOML file with two parts: the house values (loudness target, safe zones, caption style) and the ordered steps. A step is either a tool call or a stop, a question for a person. In a step's arguments, `"$loudness_lufs"` pulls a number from the values in the same file, so each number lives in one place. `{input}`, `{name}` and `{reference}` are filled in from the call.

```toml
[values]
loudness_lufs = -14.0
safe_zone = [0.193, 0.778]

[[steps]]
tool = "spec_check"
args = { path = "{input}", profile = "reel-9x16" }
halt_on_fail = true

[[steps]]
tool = "contact_sheet"
args = { input = "{input}", output = "{name}/sheet.png", cols = 9, rows = 4 }

[[steps]]
stop = "Show the person out/{name}/sheet.png: hands, eyes, captions inside 0.193-0.778, the last frame."

[[steps]]
tool = "master_export"
args = { input = "{input}", output = "{name}/final.mp4", target_lufs = "$loudness_lufs" }
```

| Recipe | For | Steps |
|---|---|---|
| [`reel-final`](recipes/reel-final.toml) | a rendered 9:16 reel (AI UGC ad, talking tip) | QC → contact sheet → stop → master at −14 LUFS → QC against the source |
| [`heygen-9x16`](recipes/heygen-9x16.toml) | a captioned HeyGen avatar video | QC against the raw HeyGen file (1080×1920, 25 fps, same length) → contact sheet → stop → master at −14 → QC again |
| [`take-qc`](recipes/take-qc.toml) | one generated take (Seedance, MiniMax) before editing | QC → 8×2 strip for hands, mic and eyes → loudness → stop: keep or regenerate? |
| [`voice-prep`](recipes/voice-prep.toml) | a loose voice or sound before mixing | loudness → level to −16 LUFS (`.m4a`) |

### How a stop works

`run_recipe` returns `"status": "stopped"` with the question and the step to resume from. The agent shows the person what the question names, and on their yes calls `run_recipe` again with `from_step`. The tool cannot check that a human said yes, only that the run paused. The pause is there so the agent has a natural place to ask. Every step's full answer is appended to `out/{name}/recipe-log.jsonl`, so you can see afterwards what ran and when it resumed.

A run also ends early with `"status": "halted"` when a step marked `halt_on_fail` fails, or with `"failed"` when a tool errors. In both cases `from_step` says where to pick up.

### The house values, in public

Everything we tuned by hand is in the recipe files, with exact numbers:

| Value | Number | Where it comes from |
|---|---|---|
| Final master | −14 LUFS integrated, −1.5 dBTP, LRA 11 | every approved recipe; loudness is set per recipe, never fixed in code |
| Loose voices and sounds before mixing | −16 LUFS | our voice and sound-library scripts |
| Safe box for all content | 0.193-0.778 of the height | measured on Instagram Reels screenshots; TikTok and Shorts differ |
| Side margin | ~9% each side | platforms crop the sides on tall phones |
| Caption baseline | 0.53-0.60 (avatar videos: block bottom at 0.73, under the chin) | the same measurements |
| Captions | Inter 900, white with a black outline, 68 px, 120 px side margins, 3-6 words per phrase, no animation | anti-AI-slop bible, below |
| Take strip | 8 × 2 frames | talking-tip recipe |
| Review sheet | 9 × 4 frames, last frame always included | finished-reel QC |

The caption rules come from our anti-AI-slop edit bible, which was built from the carousel "Everyone edits with Claude, and it shows" by @millee.md. Its five rules are TikTok-style sans captions instead of italic serif, real footage you find yourself, flat overlays with no animation, cutting the dead air, and structure instead of kinetic text. The rules are theirs; we only wrote down how we apply them.

## Examples

These were made with our own pipeline on our own clips: a 9:16 promo for [Mesa](https://reservacionesmesa.es) and a Seedance take of Maya, an AI-generated character from one of our UGC ads. They are real answers from the release build, produced by `bin/make_examples.py`; all of them are in [`docs/examples/answers.json`](docs/examples/answers.json).

`spec_check` on the Mesa promo, which fails on one thing: it has no audio track.

```json
{"path":"reel.mp4","verdict":"fail","passed":6,"size":"1080x1920","fps":60.0,"duration_secs":19.8,
 "issues":[{"check":"audio","verdict":"fail","detail":"no audio stream"}]}
```

`reel-final` halts on the same file at step 1, before anything is mastered:

```json
{"recipe":"reel-final","status":"halted","step":1,"of":5,"from_step":1,
 "steps":["1 spec_check: fail (audio)"],"log":"out/reel/recipe-log.jsonl"}
```

`contact_sheet`: 36 frames, ending on the last one (19.783 s). Downscaled for this page.

```json
{"output":"out/sheet-reel.png","frames":36,"grid":"9x4","includes_last":true,"last_frame_secs":19.783}
```

![Contact sheet of the Mesa promo: 36 frames from the chat booking to the end card](docs/examples/sheet-reel.jpg)

`take-qc` on the Seedance take runs three steps, then stops for a person:

```json
{"recipe":"take-qc","status":"stopped","step":4,"of":4,
 "ask":"Show the person out/take/take-strip.png. Check hands, mic and eyes, and compare the words to the script (an extra word means babble: regenerate). Keep the take or regenerate it?",
 "steps":["1 spec_check: pass","2 contact_sheet: out/take/take-strip.png","3 loudness: -14.3 LUFS, TP -1.1"]}
```

![8×2 strip of an AI-generated talking take (Seedance via CapCut), for checking hands, mouth and eyes](docs/examples/take-strip.jpg)

`master_export` with the market's AI label. The loudness is measured on the written file:

```json
{"output":"out/take/final.mp4","after":{"i_lufs":-13.9,"tp_dbtp":-1.5,"lra_lu":2.6},"metadata_clean":true,"ai_label":true}
```

An escape attempt, refused in one line:

```
cut  {"output": "../outside.mp4", ...}   →   output must not contain .. or a drive prefix
```

## Measured

Full tables are in [docs/measurements-v0.2.0.md](docs/measurements-v0.2.0.md). Each row compares the same work done both ways: the tool, against the Bash command an agent runs today.

- `tools/list` is 3,018 bytes for all eight tools. The client loads it once per session.
- Answers are 65-234 bytes. Against what Bash prints for the same work, they are about 3× smaller than a well-written `ffprobe`, 22-59× smaller than a full `ffprobe` dump, 38-43× smaller for a contact sheet, and 160-370× smaller for loudness and mastering.
- Server memory is 7.0 MiB idle and 22 MiB at peak, not counting ffmpeg.
- Time added at p50 was 0 to +105 ms in a first run and up to +624 ms in a second run on a busy PC; see the measurements for both. ffmpeg does the same work either way.
- Equivalence with the scripts it replaces:
  - `master_export` against the approved recipe command: identical video and audio `framemd5`, ffprobe facts and loudness.
  - `loudness` against `ebur128=peak=true`: identical numbers.
  - `spec_check` against `qc_gate.py`: identical verdicts, check by check.

Not measured yet: tokens spent on a whole task with and without the server, and agent retries.

The v0.1 demo videos (including the STE100 "with and without the tool" reel) and the original problem write-up are in a separate repo, [video-mcp-rs-examples](https://github.com/cryptoblinx/video-mcp-rs-examples), so this one stays small.

## Configure

You need `ffmpeg` and `ffprobe` on your `PATH`. Then build the binary:

```
cargo build --release
```

Add it to your MCP client:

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

Put your footage under `VIDEO_MCP_ROOT`. Everything the tools make lands in `VIDEO_MCP_ROOT/out/`.

| Setting | Default |
|---|---|
| `VIDEO_MCP_ROOT` | required; an absolute folder |
| `VIDEO_MCP_TIMEOUT_SECS` | 600 (range 1-3600), per ffmpeg run |

| Limit | Value |
|---|---|
| `cut` length | 120 s |
| `concat` inputs | 2-12 |
| `contact_sheet` | up to 12 × 8, thumbs 80-480 px |
| `master_export` | −36…−5 LUFS, TP −9…0, LRA 1…20 |
| Output types | mp4, mov, m4v, mkv, webm (plus m4a from `master_export`, png from `contact_sheet`) |

## Develop

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests make their own synthetic clips (a test pattern and a tone) in temp folders, so nothing is written into the repo. The ffmpeg tests skip when ffmpeg is missing, unless `VIDEO_MCP_REQUIRE_FFMPEG` is set; CI sets it on Linux and Windows. To measure, run `python -I bin/bench.py --help`. To rebuild the examples, run `python -I bin/make_examples.py --help`.

```
src/        the server: paths (jail), ffmpeg (runner), one module per tool, recipe, schema
recipes/    the four recipes, compiled into the binary
tests/      unit, recipe and end-to-end MCP tests
bin/        bench.py, make_examples.py
docs/       measurements and examples
```

Known limits: rmcp's own errors for malformed parameters are not capped at 300 characters, and `concat` doesn't compare pixel aspect ratio or codec profile.

## License

MIT OR Apache-2.0.
