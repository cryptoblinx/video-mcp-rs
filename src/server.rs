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
use crate::paths::{MASTER_EXTS, PNG_EXTS, Root, VIDEO_EXTS};
use crate::probe::{self, ProbeOut, echo_path};
use crate::qc::{self, SpecArgs};
use crate::recipe;
use crate::sheet::{self, SheetArgs};
use serde_json::{Value, json};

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
    /// exact re-encodes.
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

    #[tool(description = "Join clips without re-encoding; refuses mismatches.")]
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
        description = "QC: aspect, size, codecs, length, fps, audio, safe zone, hidden metadata. Lists failures only.",
        annotations(read_only_hint = true)
    )]
    async fn spec_check(&self, Parameters(a): Parameters<SpecArgs>) -> Answer {
        let r = async {
            let (path, shown) = self.read(&a.path)?;
            let reference_duration = match &a.reference {
                Some(rp) => {
                    let (rpath, _) = self.read(rp)?;
                    let m = probe::probe(&rpath).await?;
                    Some(
                        m.video_duration
                            .or(m.duration)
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

    #[tool(description = "Final master: loudnorm, video copied, AAC 48k, metadata stripped.")]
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
            let (output, shown) = self.write(&a.output, a.overwrite, MASTER_EXTS)?;
            json(&audio::master_export(&input, &output, &p, a.overwrite, &shown).await?)
        };
        self.done("master_export", r.await)
    }

    #[tool(description = "PNG grid of frames, last frame included.")]
    async fn contact_sheet(&self, Parameters(a): Parameters<SheetArgs>) -> Answer {
        let r = async {
            sheet::check_args(&a)?;
            let (input, _) = self.read(&a.input)?;
            let (output, shown) = self.write(&a.output, a.overwrite, PNG_EXTS)?;
            json(&sheet::contact_sheet(&input, &output, &a, &shown).await?)
        };
        self.done("contact_sheet", r.await)
    }

    #[tool(description = "Run a recipe. At a stop, show the person, then resume with from_step.")]
    async fn run_recipe(&self, Parameters(a): Parameters<RecipeArgs>) -> Answer {
        let r = self.run_recipe_inner(a);
        // Step answers were already cleaned; this cleans the recipe's own errors.
        self.done("run_recipe", r.await)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RecipeArgs {
    pub recipe: recipe::Name,
    pub input: String,
    pub reference: Option<String>,
    pub name: Option<String>,
    pub from_step: Option<usize>,
    #[serde(default)]
    pub overwrite: bool,
}

/// What `run_recipe` answers. Full step answers go to `out/{name}/recipe-log.jsonl`.
#[derive(Debug, Serialize)]
pub struct RecipeOut {
    pub recipe: String,
    /// done | stopped | halted | failed
    pub status: &'static str,
    /// Step it ended on.
    pub step: usize,
    pub of: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_step: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub steps: Vec<String>,
    pub log: String,
}

/// Tools that write, and so take the run's `overwrite`.
const WRITING_TOOLS: [&str; 4] = ["cut", "concat", "master_export", "contact_sheet"];

fn args_of<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("bad step args: {e}"))
}

impl VideoServer {
    /// Call a tool by name, exactly as an MCP client would.
    pub async fn dispatch(&self, tool: &str, args: Value) -> Answer {
        match tool {
            "probe" => self.probe(Parameters(args_of(args)?)).await,
            "cut" => self.cut(Parameters(args_of(args)?)).await,
            "concat" => self.concat(Parameters(args_of(args)?)).await,
            "spec_check" => self.spec_check(Parameters(args_of(args)?)).await,
            "loudness" => self.loudness(Parameters(args_of(args)?)).await,
            "master_export" => self.master_export(Parameters(args_of(args)?)).await,
            "contact_sheet" => self.contact_sheet(Parameters(args_of(args)?)).await,
            other => Err(format!("unknown tool {other}")),
        }
    }

    async fn run_recipe_inner(&self, a: RecipeArgs) -> Answer {
        let rec = recipe::builtin(a.recipe.as_str())?;
        let name = a
            .name
            .clone()
            .unwrap_or_else(|| recipe::name_from_input(&a.input));
        recipe::check_name(&name)?;
        if rec.uses_reference() && a.reference.is_none() {
            return Err(format!(
                "recipe {} needs reference (the original file)",
                rec.name
            ));
        }
        // Fail fast on a bad input before any folder is made.
        self.read(&a.input)?;
        if let Some(r) = &a.reference {
            self.read(r)?;
        }
        let of = rec.steps.len();
        let start = a.from_step.unwrap_or(1);
        if start == 0 || start > of {
            return Err(format!("from_step must be 1..={of}"));
        }
        let (log_path, log_shown) =
            self.write(&format!("{name}/recipe-log.jsonl"), true, &["jsonl"])?;
        let fill = recipe::Fill {
            input: &a.input,
            name: &name,
            reference: a.reference.as_deref(),
        };
        let mut out = RecipeOut {
            recipe: rec.name.clone(),
            status: "done",
            step: of,
            of,
            ask: None,
            from_step: None,
            error: None,
            steps: Vec::new(),
            log: echo_path(&log_shown),
        };
        for n in start..=of {
            out.step = n;
            match rec.action(n, &fill)? {
                recipe::Action::Stop(text) => {
                    log_line(&log_path, n, "stop", &json!({ "ask": text }));
                    out.status = "stopped";
                    out.ask = Some(crate::errors::truncate(&text, 300));
                    out.from_step = (n < of).then_some(n + 1);
                    break;
                }
                recipe::Action::Call {
                    tool,
                    mut args,
                    halt_on_fail,
                } => {
                    if a.overwrite && WRITING_TOOLS.contains(&tool.as_str()) {
                        args["overwrite"] = Value::Bool(true);
                    }
                    let res = Box::pin(self.dispatch(&tool, args)).await;
                    match res {
                        Ok(text) => {
                            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                            log_line(&log_path, n, &tool, &v);
                            out.steps.push(step_summary(n, &tool, &v));
                            if halt_on_fail && v["verdict"] == "fail" {
                                out.status = "halted";
                                out.from_step = Some(n);
                                break;
                            }
                        }
                        Err(e) => {
                            log_line(&log_path, n, &tool, &json!({ "error": e }));
                            out.steps.push(format!("{n} {tool}: error"));
                            out.status = "failed";
                            out.error = Some(e);
                            out.from_step = Some(n);
                            break;
                        }
                    }
                }
            }
        }
        json(&out)
    }
}

/// One short line per step: the verdict, output or loudness, whichever the tool answers.
fn step_summary(n: usize, tool: &str, v: &Value) -> String {
    let detail = if let Some(verdict) = v["verdict"].as_str() {
        let issues: Vec<&str> = v["issues"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| i["check"].as_str())
            .collect();
        if issues.is_empty() {
            verdict.to_owned()
        } else {
            format!("{verdict} ({})", issues.join(","))
        }
    } else if let Some(o) = v["output"].as_str() {
        match v["after"]["i_lufs"].as_f64() {
            Some(i) => format!("{o} at {i} LUFS"),
            None => o.to_owned(),
        }
    } else if let Some(i) = v["i_lufs"].as_f64() {
        format!("{i} LUFS, TP {}", v["tp_dbtp"])
    } else {
        "ok".into()
    };
    crate::errors::truncate(&format!("{n} {tool}: {detail}"), 120)
}

fn log_line(path: &Path, step: usize, tool: &str, v: &Value) {
    use std::io::Write;
    let line = json!({ "step": step, "tool": tool, "answer": v });
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(f, "{line}");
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
