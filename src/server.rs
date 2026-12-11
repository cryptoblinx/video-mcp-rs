//! MCP server. Seven one-job tools; reads under VIDEO_MCP_ROOT, writes only under VIDEO_MCP_ROOT/out/.
//!
//! Answers are compact JSON text (no output schemas, to keep `tools/list` small).
//! Errors are at most 300 characters and never contain an absolute path.

use rmcp::{
    ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars::{self, JsonSchema},
    tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::audio::{self, LoudnessOut, MasterArgs, MasterParams};
use crate::edit::{self, CutMode};
use crate::paths::{PNG_EXTS, Root, VIDEO_EXTS};
use crate::probe::{self, ProbeOut, echo_path};
use crate::qc::{self, SpecArgs};
use crate::sheet::{self, SheetArgs};

pub const INSTRUCTIONS: &str = "Local ffmpeg video tools. Inputs: paths under VIDEO_MCP_ROOT. \
Outputs: paths relative to out/, never overwritten unless overwrite=true. No network. Small JSON answers.";

#[derive(Clone)]
pub struct VideoServer {
    tool_router: ToolRouter<Self>,
    root: Root,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PathArgs {
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CutArgs {
    pub input: String,
    pub output: String,
    pub start_secs: f64,
    /// Max 120.
    pub duration_secs: f64,
    /// Default copy (keyframe start); exact re-encodes.
    #[serde(default)]
    pub mode: CutMode,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConcatArgs {
    /// 1-12 files.
    pub inputs: Vec<String>,
    pub output: String,
    #[serde(default)]
    pub overwrite: bool,
}

type Answer = Result<String, String>;

fn json<T: Serialize>(v: &T) -> Answer {
    serde_json::to_string(v).map_err(|_| "could not encode answer".into())
}

#[tool_router]
impl VideoServer {
    pub fn try_new() -> Result<Self, String> {
        Ok(Self::with_root(Root::from_env()?))
    }

    pub fn with_root(root: Root) -> Self {
        Self {
            tool_router: Self::tool_router(),
            root,
        }
    }

    fn done(&self, tool: &str, r: Answer) -> Answer {
        match r {
            Ok(a) => {
                tracing::info!(tool, bytes = a.len(), "ok");
                Ok(a)
            }
            Err(e) => {
                let e = self.root.clean_error(&e);
                tracing::info!(tool, error = %e, "refused");
                Err(e)
            }
        }
    }

    fn read(&self, p: &str) -> Result<(PathBuf, String), String> {
        let path = self.root.resolve_read(p)?;
        let shown = self.root.rel_display(&path);
        Ok((path, shown))
    }

    fn write(&self, p: &str, overwrite: bool, exts: &[&str]) -> Result<(PathBuf, String), String> {
        let path = self.root.resolve_write(p, overwrite, exts)?;
        let shown = self.root.rel_display(&path);
        Ok((path, shown))
    }

    #[tool(
        description = "Duration, size, fps, codecs.",
        annotations(read_only_hint = true)
    )]
    async fn probe(&self, Parameters(a): Parameters<PathArgs>) -> Answer {
        let r = async {
            let (path, shown) = self.read(&a.path)?;
            json(&ProbeOut::from_info(&shown, &probe::probe(&path).await?))
        };
        self.done("probe", r.await)
    }

    #[tool(description = "Cut a clip.")]
    async fn cut(&self, Parameters(a): Parameters<CutArgs>) -> Answer {
        let r = async {
            edit::check_cut(a.start_secs, a.duration_secs)?;
            let (input, _) = self.read(&a.input)?;
            let (output, shown) = self.write(&a.output, a.overwrite, VIDEO_EXTS)?;
            json(
                &edit::cut(
                    &input,
                    &output,
                    a.start_secs,
                    a.duration_secs,
                    a.mode,
                    a.overwrite,
                    &shown,
                )
                .await?,
            )
        };
        self.done("cut", r.await)
    }

    #[tool(description = "Join clips without re-encoding; refuses mismatched size, fps or codecs.")]
    async fn concat(&self, Parameters(a): Parameters<ConcatArgs>) -> Answer {
        let r = async {
            if a.inputs.len() < 2 || a.inputs.len() > edit::MAX_CONCAT {
                return Err(format!("concat needs 2..={} inputs", edit::MAX_CONCAT));
            }
            let inputs = a
                .inputs
                .iter()
                .map(|p| self.root.resolve_read(p))
                .collect::<Result<Vec<_>, _>>()?;
            edit::check_concat(&inputs).await?;
            let (output, shown) = self.write(&a.output, a.overwrite, VIDEO_EXTS)?;
            json(&edit::concat(&inputs, &output, a.overwrite, &shown).await?)
        };
        self.done("concat", r.await)
    }

    #[tool(
        description = "QC a clip or still: aspect, size, codecs, duration, fps, audio, 9:16 safe zone, generator metadata. Lists only failing checks.",
        annotations(read_only_hint = true)
    )]
    async fn spec_check(&self, Parameters(a): Parameters<SpecArgs>) -> Answer {
        let r = async {
            let (path, shown) = self.read(&a.path)?;
            let reference_duration = match &a.reference {
                Some(rp) => {
                    let (rpath, _) = self.read(rp)?;
                    Some(
                        probe::probe(&rpath)
                            .await?
                            .duration
                            .ok_or("reference has no duration")?,
                    )
                }
                None => None,
            };
            let opts = qc::Options {
                profile: a.profile,
                aspect: qc::parse_aspect(a.aspect.as_deref())?,
                min_secs: a.min_secs,
                max_secs: a.max_secs,
                fps: a.fps,
                require_audio: a.require_audio.unwrap_or(true),
                safe_zone: a.safe_zone.unwrap_or(true),
                reference_duration,
            };
            let (info, checks) = qc::run_checks(&path, &opts).await;
            json(&qc::summarize(&shown, info.as_ref(), checks))
        };
        self.done("spec_check", r.await)
    }

    #[tool(
        description = "EBU R128: integrated LUFS, true peak, range.",
        annotations(read_only_hint = true)
    )]
    async fn loudness(&self, Parameters(a): Parameters<PathArgs>) -> Answer {
        let r = async {
            let (path, shown) = self.read(&a.path)?;
            let l = audio::measure(&path).await?;
            json(&LoudnessOut {
                path: echo_path(&shown),
                loudness: round_l(l),
            })
        };
        self.done("loudness", r.await)
    }

    #[tool(
        description = "Final master: loudnorm, video copied, AAC 48k, metadata stripped. Measures the result."
    )]
    async fn master_export(&self, Parameters(a): Parameters<MasterArgs>) -> Answer {
        let r = async {
            let p = MasterParams {
                target_lufs: a.target_lufs,
                true_peak: a.true_peak.unwrap_or(-1.5),
                lra: a.lra.unwrap_or(11.0),
                ai_label: a.ai_label.as_deref(),
            };
            audio::validate(&p)?;
            let (input, _) = self.read(&a.input)?;
            let (output, shown) = self.write(&a.output, a.overwrite, VIDEO_EXTS)?;
            json(&audio::master_export(&input, &output, &p, a.overwrite, &shown).await?)
        };
        self.done("master_export", r.await)
    }

    #[tool(description = "PNG grid of evenly spaced frames, last frame included.")]
    async fn contact_sheet(&self, Parameters(a): Parameters<SheetArgs>) -> Answer {
        let r = async {
            sheet::check_args(&a)?;
            let (input, _) = self.read(&a.input)?;
            let (output, shown) = self.write(&a.output, a.overwrite, PNG_EXTS)?;
            json(&sheet::contact_sheet(&input, &output, &a, &shown).await?)
        };
        self.done("contact_sheet", r.await)
    }
}

fn round_l(l: audio::Loudness) -> audio::Loudness {
    audio::Loudness {
        i_lufs: probe::round1(l.i_lufs),
        tp_dbtp: probe::round1(l.tp_dbtp),
        lra_lu: probe::round1(l.lra_lu),
    }
}

/// For tests and benches: the root this server jails to.
impl VideoServer {
    pub fn root(&self) -> &Path {
        self.root.root()
    }
}

impl VideoServer {
    /// Tool list with compacted input schemas (see [`crate::schema`]).
    pub fn compact_tools(&self) -> Vec<rmcp::model::Tool> {
        self.tool_router
            .list_all()
            .into_iter()
            .map(|mut t| {
                t.input_schema = std::sync::Arc::new(crate::schema::compact(&t.input_schema));
                t
            })
            .collect()
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for VideoServer {
    async fn list_tools(
        &self,
        _request: Option<rmcp::model::PaginatedRequestParams>,
        _context: rmcp::service::RequestContext<rmcp::RoleServer>,
    ) -> Result<rmcp::model::ListToolsResult, rmcp::ErrorData> {
        Ok(rmcp::model::ListToolsResult {
            result_type: Some(rmcp::model::ResultType::COMPLETE),
            tools: self.compact_tools(),
            meta: None,
            next_cursor: None,
            ttl_ms: None,
            cache_scope: None,
        })
    }

    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(INSTRUCTIONS)
    }
}
