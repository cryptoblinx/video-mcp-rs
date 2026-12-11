"""Measure video-mcp-rs against the way agents work today (Bash + ffmpeg/scripts), like with like.

Usage (stdlib only):
    python -I bin/bench.py --server target/release/video-mcp-rs \
        --qc-gate <path>/bin/content-factory/qc_gate.py \
        --sample reel=<reel.mp4> --sample seedance=<take.mp4> --sample minimax=<take.mp4> \
        --runs 10 --out docs/measurements.md

Every sample is copied into a fresh temp root; nothing is written next to the originals.
For each pair the same work is done both ways (copy vs copy, encode vs encode).
Equivalence: master_export vs the approved recipe command (framemd5 of video and audio,
ffprobe facts, loudness), loudness vs ebur128 as the scripts call it, spec_check vs qc_gate.py.
"""

from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

RECIPE_MASTER = ["-af", "loudnorm=I=-14:TP=-1.5:LRA=11", "-c:v", "copy", "-c:a", "aac", "-b:a", "192k",
                 "-ar", "48000", "-map_metadata", "-1", "-fflags", "+bitexact"]


class Server:
    def __init__(self, exe: str, root: Path):
        env = dict(os.environ, VIDEO_MCP_ROOT=str(root), RUST_LOG="warn")
        self.p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  env=env, text=True, encoding="utf-8", bufsize=1)
        self.n = 0
        self.call_raw("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                     "clientInfo": {"name": "bench", "version": "0"}})
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def _send(self, msg: dict) -> None:
        self.p.stdin.write(json.dumps(msg) + "\n")
        self.p.stdin.flush()

    def call_raw(self, method: str, params: dict) -> tuple[str, dict]:
        self.n += 1
        self._send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        while True:
            line = self.p.stdout.readline()
            msg = json.loads(line)
            if msg.get("id") == self.n:
                return line.strip(), msg.get("result", {})

    def tool(self, name: str, args: dict) -> tuple[str, float, bool]:
        t = time.perf_counter()
        _, res = self.call_raw("tools/call", {"name": name, "arguments": args})
        dt = time.perf_counter() - t
        return res["content"][0]["text"], dt, bool(res.get("isError"))

    def close(self) -> None:
        self.p.kill()
        self.p.wait()


def rss(pid: int) -> tuple[int, int]:
    """(current, peak) resident bytes of a process."""
    if sys.platform == "win32":
        class PMC(ctypes.Structure):
            _fields_ = [("cb", ctypes.c_ulong), ("PageFaultCount", ctypes.c_ulong),
                        ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                        ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                        ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                        ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t)]
        h = ctypes.windll.kernel32.OpenProcess(0x0410, False, pid)
        pmc = PMC()
        pmc.cb = ctypes.sizeof(PMC)
        ctypes.windll.psapi.GetProcessMemoryInfo(h, ctypes.byref(pmc), pmc.cb)
        ctypes.windll.kernel32.CloseHandle(h)
        return pmc.WorkingSetSize, pmc.PeakWorkingSetSize
    status = Path(f"/proc/{pid}/status").read_text()
    kb = {l.split(":")[0]: int(l.split()[1]) for l in status.splitlines() if l.startswith(("VmRSS", "VmHWM"))}
    return kb["VmRSS"] * 1024, kb["VmHWM"] * 1024


def sh(args: list[str], cwd: Path) -> tuple[int, float, int]:
    """Run like an agent's Bash call: return (bytes the agent reads, seconds, exit code)."""
    t = time.perf_counter()
    r = subprocess.run(args, cwd=cwd, capture_output=True)
    return len(r.stdout) + len(r.stderr), time.perf_counter() - t, r.returncode


def pct(xs: list[float], p: float) -> float:
    xs = sorted(xs)
    return xs[min(len(xs) - 1, round(p * (len(xs) - 1)))]


def framemd5(path: Path, stream: str) -> str:
    out = subprocess.run(["ffmpeg", "-v", "error", "-i", str(path), "-map", stream, "-f", "framemd5", "-"],
                         capture_output=True, text=True, check=True).stdout
    body = "\n".join(l for l in out.splitlines() if not l.startswith("#"))
    return hashlib.sha256(body.encode()).hexdigest()[:16]


def ebur128(path: Path) -> tuple[float, float, float]:
    err = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", str(path), "-af", "ebur128=peak=true",
                          "-f", "null", "-"], capture_output=True, text=True).stderr
    s = err[err.rfind("Summary:"):]
    val = lambda k: float(next(l.split()[1] for l in s.splitlines() if l.strip().startswith(k)))
    return val("I:"), val("Peak:"), val("LRA:")


def facts(path: Path) -> dict:
    v = json.loads(subprocess.run(["ffprobe", "-v", "error", "-show_entries",
                                   "stream=codec_name,width,height,avg_frame_rate,sample_rate,channels:format=duration",
                                   "-of", "json", str(path)], capture_output=True, text=True).stdout)
    return {"streams": v.get("streams"), "duration": round(float(v["format"]["duration"]), 2)}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", required=True)
    ap.add_argument("--qc-gate", required=True)
    ap.add_argument("--sample", action="append", required=True, help="name=path")
    ap.add_argument("--runs", type=int, default=10)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    exe = str(Path(a.server).resolve())
    lines: list[str] = []
    rows: list[tuple] = []
    equiv: list[str] = []
    skipped: list[str] = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        samples = {}
        for spec in a.sample:
            name, _, src = spec.partition("=")
            dst = root / f"{name}{Path(src).suffix}"
            shutil.copyfile(src, dst)
            samples[name] = dst.name
        srv = Server(exe, root)
        idle_rss = rss(srv.p.pid)[0]
        raw_list, res = srv.call_raw("tools/list", {})
        tools_bytes = len(json.dumps(res["tools"], separators=(",", ":")))
        peak_rss = 0
        for name, f in samples.items():
            probe = json.loads(srv.tool("probe", {"path": f})[0])
            work: list[tuple[str, callable, callable]] = [
                ("probe (full ffprobe json)", lambda: srv.tool("probe", {"path": f}),
                 lambda: sh(["ffprobe", "-v", "quiet", "-print_format", "json", "-show_format", "-show_streams", f], root)),
                ("probe (tight ffprobe)", lambda: srv.tool("probe", {"path": f}),
                 lambda: sh(["ffprobe", "-v", "error", "-show_entries",
                             "stream=codec_name,width,height,avg_frame_rate:format=duration,size", "-of", "json", f], root)),
                ("loudness", lambda: srv.tool("loudness", {"path": f}),
                 lambda: sh(["ffmpeg", "-hide_banner", "-nostats", "-i", f, "-af", "ebur128=peak=true", "-f", "null", "-"], root)),
                ("spec_check vs qc_gate.py", lambda: srv.tool("spec_check", {"path": f, "profile": "basic"}),
                 lambda: qc_gate_run(a.qc_gate, root, f)),
                ("contact_sheet 9x4", lambda: srv.tool("contact_sheet", {"input": f, "output": f"sheet-{name}.png", "overwrite": True}),
                 lambda: sh(sheet_cmd(probe, f, root / "out" / f"bash-sheet-{name}.png"), root)),
                ("master_export -14", lambda: srv.tool("master_export", {"input": f, "output": f"m-{name}.mp4", "target_lufs": -14, "overwrite": True}),
                 lambda: master_bash(f, root / "out" / f"bash-m-{name}.mp4", root)),
            ]
            if not probe.get("audio_codec"):
                work = [w for w in work if w[0].split(" ")[0] not in ("loudness", "master_export")]
                skipped.append(name)
            for label, mcp, bash in work:
                runs = a.runs if "master" not in label else max(3, a.runs // 2)
                m_t, b_t, m_b, b_b = [], [], [], []
                for _ in range(runs):
                    text, dt, err = mcp()
                    assert not err, f"{label} {name}: {text}"
                    m_t.append(dt)
                    m_b.append(len(text.encode()))
                    bb, bt, code = bash()
                    b_t.append(bt)
                    b_b.append(bb)
                peak_rss = max(peak_rss, rss(srv.p.pid)[1])
                rows.append((name, label, statistics.median(m_b), max(m_b), statistics.median(b_b),
                             pct(m_t, .5), pct(m_t, .95), pct(b_t, .5), pct(b_t, .95), text))
            equiv.extend(equivalence(srv, root, name, f, a.qc_gate))
        srv.close()
    lines += [f"# video-mcp-rs measurements ({time.strftime('%Y-%m-%d')})", "",
              f"Release build, Windows, {len(samples)} own sample clips, {a.runs} runs per pair (master: {max(3, a.runs // 2)}).",
              "Bash side = the bytes an agent reads back from the same command run today (stdout + stderr).",
              f"Clips without an audio track (no loudness or master rows): {', '.join(skipped) or 'none'}.", "",
              "## Fixed cost", "",
              f"- `tools/list`: **{tools_bytes} bytes** for all {len(res["tools"])} tools (~{tools_bytes // 4} tokens), paid once per session.",
              f"- Server RSS: **{idle_rss / 2**20:.1f} MiB idle**, **{peak_rss / 2**20:.1f} MiB peak** over the whole run (ffmpeg itself not counted).", "",
              "## Per answer and time", "",
              "| Sample | Work | MCP bytes (median / max) | Bash bytes (median) | Ratio | MCP p50 / p95 s | Bash p50 / p95 s | Overhead p50 |",
              "|---|---|---|---|---|---|---|---|"]
    for name, label, mb, mmax, bb, mp50, mp95, bp50, bp95, _ in rows:
        lines.append(f"| {name} | {label} | {mb:.0f} / {mmax} | {bb:.0f} | {bb / mb:.1f}x | {mp50:.3f} / {mp95:.3f} | "
                     f"{bp50:.3f} / {bp95:.3f} | {(mp50 - bp50) * 1000:+.0f} ms |")
    lines += ["", "## Equivalence", ""] + equiv + ["", "## Sample answers", ""]
    seen = set()
    for name, label, *_, text in rows:
        if label not in seen:
            seen.add(label)
            lines += [f"`{label.split(' ')[0]}` on `{name}`:", "", "```json", text, "```", ""]
    Path(a.out).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))
    return 0


def sheet_cmd(probe: dict, f: str, out: Path) -> list[str]:
    """The same frames our tool picks, as a plain ffmpeg call (same work, for timing)."""
    fps = probe["fps"]
    total = round(probe["duration_secs"] * fps)
    n = min(36, total)
    picks = sorted({round(i * (total - 1) / (n - 1)) for i in range(n)})
    sel = "+".join(f"eq(n,{i})" for i in picks)
    return ["ffmpeg", "-y", "-i", f, "-vf", f"select='{sel}',scale=240:-2,tile=9x4", "-fps_mode", "vfr",
            "-frames:v", "1", "-update", "1", str(out)]


def master_bash(f: str, out: Path, root: Path) -> tuple[int, float, int]:
    """Recipe master + the loudness re-check the recipes do after it (same work as master_export)."""
    b1, t1, c1 = sh(["ffmpeg", "-y", "-i", f] + RECIPE_MASTER + [str(out)], root)
    b2, t2, _ = sh(["ffmpeg", "-hide_banner", "-nostats", "-i", str(out), "-af", "ebur128=peak=true", "-f", "null", "-"], root)
    return b1 + b2, t1 + t2, c1


def qc_gate_run(script: str, root: Path, f: str) -> tuple[int, float, int]:
    """qc_gate.py as an agent runs it: stdout, then reading qc_report.md."""
    out = root / "qc-bash"
    t = time.perf_counter()
    r = subprocess.run([sys.executable, "-I", script, "--input", f, "--out", str(out)], cwd=root, capture_output=True)
    dt = time.perf_counter() - t
    report = (out / "qc_report.md").read_bytes()
    return len(r.stdout) + len(r.stderr) + len(report), dt, r.returncode


def equivalence(srv: Server, root: Path, name: str, f: str, qc_gate: str) -> list[str]:
    out: list[str] = [f"### {name}", ""]
    if (root / "out" / f"m-{name}.mp4").exists():
        out += audio_equivalence(srv, root, name, f)
    else:
        out.append("- no audio track: loudness and master_export not run on this clip")
    return out + spec_equivalence(srv, root, name, f, qc_gate)


def audio_equivalence(srv: Server, root: Path, name: str, f: str) -> list[str]:
    out: list[str] = []
    # master_export vs the approved recipe command
    ours, theirs = root / "out" / f"m-{name}.mp4", root / "out" / f"bash-m-{name}.mp4"
    for stream, label in (("0:v:0", "video"), ("0:a:0", "audio")):
        a_, b_ = framemd5(ours, stream), framemd5(theirs, stream)
        out.append(f"- master_export {label} framemd5: {'**identical**' if a_ == b_ else f'DIFFERENT ({a_} vs {b_})'}")
    fa, fb = facts(ours), facts(theirs)
    out.append(f"- master_export ffprobe facts: {'**identical**' if fa == fb else f'DIFFERENT {fa} vs {fb}'}")
    la, lb = ebur128(ours), ebur128(theirs)
    out.append(f"- master_export loudness I/TP/LRA: ours {la}, recipe {lb}: {'**identical**' if la == lb else 'DIFFERENT'}")
    # loudness tool vs ebur128 as the scripts run it
    mine = json.loads(srv.tool("loudness", {"path": f})[0])
    ref = ebur128(root / f)
    same = (mine["i_lufs"], mine["tp_dbtp"], mine["lra_lu"]) == ref
    out.append(f"- loudness vs `ebur128=peak=true`: ours {(mine['i_lufs'], mine['tp_dbtp'], mine['lra_lu'])}, script {ref}: "
               f"{'**identical**' if same else 'DIFFERENT'}")
    return out


def spec_equivalence(srv: Server, root: Path, name: str, f: str, qc_gate: str) -> list[str]:
    out: list[str] = []
    # spec_check vs qc_gate.py, check by check
    rep = root / f"qc-{name}"
    subprocess.run([sys.executable, "-I", qc_gate, "--input", f, "--out", str(rep)], cwd=root, capture_output=True)
    py = json.loads((rep / "qc_report.json").read_text())["files"][0]
    py_checks = {c["name"]: c["verdict"] for c in py["checks"]}
    mine = json.loads(srv.tool("spec_check", {"path": f, "profile": "basic"})[0])
    rs_checks = {k: "pass" for k in py_checks}
    for issue in mine.get("issues", []):
        rs_checks[issue["check"]] = issue["verdict"]
    diff = {k: (py_checks[k], rs_checks.get(k)) for k in py_checks if py_checks[k] != rs_checks.get(k)}
    out.append(f"- spec_check vs qc_gate.py ({len(py_checks)} checks, verdict {py['verdict']} / {mine['verdict']}): "
               + ("**identical**" if not diff and py["verdict"] == mine["verdict"] else f"DIFFERENT {diff}"))
    out.append("")
    return out


if __name__ == "__main__":
    sys.exit(main())
