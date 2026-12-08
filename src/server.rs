//! MCP server: probe / cut / concat / title_card under VIDEO_MCP_ROOT.

use rmcp::{
    Json, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars::{self, JsonSchema},
    tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};

use crate::ffmpeg::{self, EditOut, ProbeOut};
use crate::paths::Root;

pub const INSTRUCTIONS: &str = "Local ffmpeg video tools for agents. All paths must stay under \
VIDEO_MCP_ROOT. No network. Prefer these over dumping ffmpeg help or Make blueprints into context. \
Each result includes result_chars so you can measure context diet.";

#[derive(Clone)]
pub struct VideoServer {
    tool_router: ToolRouter<Self>,
    root: Root,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ProbeArgs {
    /// Path under VIDEO_MCP_ROOT (relative or absolute).
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutArgs {
    pub input: String,
    pub output: String,
    /// Start time in seconds.
    pub start_secs: f64,
    /// Clip length in seconds (max 120).
    pub duration_secs: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConcatArgs {
    /// 1..=12 inputs under VIDEO_MCP_ROOT.
    pub inputs: Vec<String>,
    pub output: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TitleCardArgs {
    pub output: String,
    /// Main line (problem). Max 80 chars; no quotes/colons.
    pub line1: String,
    /// Supporting metric line. Max 120 chars.
    pub line2: String,
    /// Duration seconds (max 120).
    pub duration_secs: f64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ProbeOutput {
    pub path: String,
    pub duration_secs: Option<f64>,
    pub width: Option<u64>,
    pub height: Option<u64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub size_bytes: Option<u64>,
    pub result_chars: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct EditOutput {
    pub output: String,
    pub duration_secs: Option<f64>,
    pub size_bytes: Option<u64>,
    pub result_chars: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn from_probe(p: ProbeOut) -> ProbeOutput {
    ProbeOutput {
        path: p.path,
        duration_secs: p.duration_secs,
        width: p.width,
        height: p.height,
        video_codec: p.video_codec,
        audio_codec: p.audio_codec,
        size_bytes: p.size_bytes,
        result_chars: p.result_chars,
        note: p.note,
    }
}

fn from_edit(e: EditOut) -> EditOutput {
    EditOutput {
        output: e.output,
        duration_secs: e.duration_secs,
        size_bytes: e.size_bytes,
        result_chars: e.result_chars,
        note: e.note,
    }
}

#[tool_router]
impl VideoServer {
    pub fn try_new() -> Result<Self, String> {
        Ok(Self {
            tool_router: Self::tool_router(),
            root: Root::from_env()?,
        })
    }

    #[tool(
        description = "Probe a local media file under VIDEO_MCP_ROOT. Returns compact duration/size/codecs only (context diet). No network.",
        annotations(title = "Probe media", read_only_hint = true, open_world_hint = false)
    )]
    async fn probe(&self, Parameters(args): Parameters<ProbeArgs>) -> Result<Json<ProbeOutput>, String> {
        let path = self.root.resolve(&args.path)?;
        let display = self.root.rel_display(&path);
        let out = ffmpeg::probe(&path, &display).await?;
        tracing::info!(
            tool = "probe",
            allow = true,
            result_chars = out.result_chars,
            "probe"
        );
        Ok(Json(from_probe(out)))
    }

    #[tool(
        description = "Cut a clip with ffmpeg stream-copy when possible. Paths under VIDEO_MCP_ROOT. duration_secs max 120.",
        annotations(title = "Cut clip", read_only_hint = false, open_world_hint = false)
    )]
    async fn cut(&self, Parameters(args): Parameters<CutArgs>) -> Result<Json<EditOutput>, String> {
        let input = self.root.resolve(&args.input)?;
        let output = self.root.resolve(&args.output)?;
        let display = self.root.rel_display(&output);
        let out = ffmpeg::cut(&input, &output, args.start_secs, args.duration_secs, &display).await?;
        tracing::info!(
            tool = "cut",
            allow = true,
            result_chars = out.result_chars,
            "cut"
        );
        Ok(Json(from_edit(out)))
    }

    #[tool(
        description = "Concat 1..=12 clips under VIDEO_MCP_ROOT via ffmpeg concat demuxer (stream-copy).",
        annotations(title = "Concat clips", read_only_hint = false, open_world_hint = false)
    )]
    async fn concat(
        &self,
        Parameters(args): Parameters<ConcatArgs>,
    ) -> Result<Json<EditOutput>, String> {
        let mut inputs = Vec::new();
        for p in &args.inputs {
            inputs.push(self.root.resolve(p)?);
        }
        let output = self.root.resolve(&args.output)?;
        let display = self.root.rel_display(&output);
        let out = ffmpeg::concat(&inputs, &output, &display).await?;
        tracing::info!(
            tool = "concat",
            allow = true,
            result_chars = out.result_chars,
            inputs = inputs.len(),
            "concat"
        );
        Ok(Json(from_edit(out)))
    }

    #[tool(
        description = "Render a 1280x720 title card stating the problem (line1) and a metric (line2). Paths under VIDEO_MCP_ROOT.",
        annotations(title = "Title card", read_only_hint = false, open_world_hint = false)
    )]
    async fn title_card(
        &self,
        Parameters(args): Parameters<TitleCardArgs>,
    ) -> Result<Json<EditOutput>, String> {
        let output = self.root.resolve(&args.output)?;
        let display = self.root.rel_display(&output);
        let out = ffmpeg::title_card(
            &output,
            &args.line1,
            &args.line2,
            args.duration_secs,
            &display,
        )
        .await?;
        tracing::info!(
            tool = "title_card",
            allow = true,
            result_chars = out.result_chars,
            "title_card"
        );
        Ok(Json(from_edit(out)))
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for VideoServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}
