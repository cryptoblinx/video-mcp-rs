"""Make the README examples: real answers and contact sheets from the server, on our own clips.

Usage (stdlib only):
    python -I bin/make_examples.py --server target/release/video-mcp-rs \
        --sample reel=<reel.mp4> --sample take=<take.mp4> --out docs/examples

Samples are copied into a temp root; only the tool answers (JSON) and the contact sheets (PNG)
are written to --out. No video is copied into the repo.
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from bench import Server  # noqa: E402

CALLS = [
    ("reel", "probe", {"path": "{f}"}),
    ("reel", "spec_check", {"path": "{f}"}),
    ("reel", "contact_sheet", {"input": "{f}", "output": "sheet-reel.png", "cols": 9, "rows": 4, "thumb_width": 160}),
    ("reel", "run_recipe", {"recipe": "reel-final", "input": "{f}", "name": "reel"}),
    ("take", "probe", {"path": "{f}"}),
    ("take", "loudness", {"path": "{f}"}),
    ("take", "spec_check", {"path": "{f}", "profile": "basic"}),
    ("take", "run_recipe", {"recipe": "take-qc", "input": "{f}", "name": "take"}),
    ("take", "master_export", {"input": "{f}", "output": "take/final.mp4", "target_lufs": -14, "ai_label": "AI-generated content"}),
    ("take", "spec_check", {"path": "out/take/final.mp4", "profile": "basic", "safe_zone": False}),
    ("take", "cut", {"input": "{f}", "output": "../outside.mp4", "start_secs": 0, "duration_secs": 2}),
]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--sample", action="append", required=True, help="name=path")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    dest = Path(a.out)
    dest.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        files = {}
        for spec in a.sample:
            name, _, src = spec.partition("=")
            files[name] = f"{name}{Path(src).suffix}"
            shutil.copyfile(src, root / files[name])
        srv = Server(str(Path(a.server).resolve()), root)
        answers = []
        for sample, tool, args in CALLS:
            args = json.loads(json.dumps(args).replace("{f}", files[sample]))
            text, _, err = srv.tool(tool, args)
            answers.append({"sample": sample, "tool": tool, "args": args, "error": err, "answer": text})
        srv.close()
        for png in (root / "out").rglob("*.png"):
            shutil.copyfile(png, dest / png.name)
    (dest / "answers.json").write_text(json.dumps(answers, indent=2) + "\n", encoding="utf-8")
    for x in answers:
        print(f"{x['sample']:5} {x['tool']:14} {'ERR ' if x['error'] else ''}{x['answer']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
