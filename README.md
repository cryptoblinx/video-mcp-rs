# video-mcp-rs

Agent Raft **video plank**: local `ffmpeg` / `ffprobe` tools for agents — **probe**, **cut**, **concat**, **title_card**.

## Which problem

| Pain | Without this plank | With this plank |
| --- | --- | --- |
| Token bloat | Paste Make blueprints / full ffprobe dumps | Tiny JSON + `result_chars` metric |
| Wander | Arbitrary paths, filters, cloud | `VIDEO_MCP_ROOT` jail, fixed presets, no network |
| Process sprawl | Editor / Make run per cut | One MCP + local ffmpeg |

See [PROBLEM.md](PROBLEM.md).

## Caps

| Limit | Value |
| --- | --- |
| Probe JSON | ~2_000 characters (compact fields only) |
| Clip duration | 120 seconds |
| Concat inputs | 12 |
| Egress | none |

## Configure (Cursor)

```json
{
  "mcpServers": {
    "video": {
      "command": "video-mcp-rs",
      "env": {
        "VIDEO_MCP_ROOT": "C:/Users/you/videos-sandbox"
      }
    }
  }
}
```

## Tests

```
cargo test
cargo clippy --all-targets -- -D warnings
```

Dogfood demo (writes under `demo/`):

```
$env:VIDEO_MCP_ROOT = (Resolve-Path .\demo).Path
cargo test --test dogfood_demo -- --nocapture
```

## License

MIT OR Apache-2.0.
