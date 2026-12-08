# Which problem — and how we measure it

Agent video pipelines usually fail in three places (same shape as Agent Raft):

| Pain | What happens today | Raft target |
| --- | --- | --- |
| **Token bloat** | Agent dumps full ffmpeg help, Make scenario JSON, or long skill essays into context | Tools return **tiny JSON** (probe ≤2k chars; notes short) |
| **RAM / process sprawl** | One Python GUI / Make run / fat editor per cut | One long-lived MCP + local `ffmpeg` |
| **Wander** | Model invents filters, paths, and cloud uploads | Allowlisted root only; fixed presets; no network from the tool |

## Metrics (dogfood)

When you replace a Make/manual step with this plank, record:

1. **Median tool result bytes** — aim ≪ pasting a Make blueprint or Remotion project tree.
2. **RSS of the MCP process** — should stay small vs an editor/IDE automation session.
3. **Open egress** — must stay **zero** from `video-mcp-rs` (ffmpeg local only).
4. **Rule density** — motion/edit guidelines live as short contracts the tools enforce (duration caps, root jail), not as a novel in the prompt.

## Why this plank exists

Agents need to **edit footage**, not **explain ffmpeg**.  
`probe` / `cut` / `concat` / `title_card` are the choke points: small answers, bounded writes, measurable before/after.
